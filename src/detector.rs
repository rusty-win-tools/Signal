use image::RgbImage;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    Picture {
        changed_percent: f32,
    },
    Text,
    Contains(String),
    Below(f64),
    Color {
        rgb: [u8; 3],
        tolerance: u8,
        percent: f32,
    },
    Complete,
}

impl Rule {
    pub fn uses_ocr(&self) -> bool {
        !matches!(self, Self::Picture { .. } | Self::Color { .. })
    }

    pub fn alert(&self) -> &'static str {
        match self {
            Self::Picture { .. } => "The selected image changed.",
            Self::Text => "The text in your region changed.",
            Self::Contains(_) => "The requested text is visible.",
            Self::Below(_) => "The number is below your limit.",
            Self::Color { .. } => "The target color is visible.",
            Self::Complete => "Progress is complete.",
        }
    }
}

#[derive(Debug)]
pub struct Reading {
    pub value: String,
    pub status: String,
    pub alert: bool,
}

pub struct Detector {
    rule: Rule,
    confirmations: u8,
    cooldown: Duration,
    last_alert: Option<Duration>,
    image: Option<RgbImage>,
    text: Option<String>,
    candidate: String,
    streak: u8,
    misses: u8,
    latched: bool,
}

fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// A tight selection with one unambiguous amount is safer than alerting on e.g. a quantity
// beside a price. Support 1,234.50 and 1.234,50 without treating thousands as decimals.
fn amount(text: &str) -> Option<f64> {
    let text = text.trim();
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let end = text[start..]
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
        .map_or(text.len(), |n| n + start);
    let suffix = &text[end..];
    if suffix.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let token = &text[start..end];
    let prefix = text[..start].trim_end();
    let negative = prefix.ends_with(['-', '−'])
        || prefix
            .trim_end_matches(['$', '€', '£', '¥'])
            .trim_end()
            .ends_with(['-', '−']);
    let decimal = token.rfind(['.', ',']).filter(|&i| token.len() - i != 4);
    let (integer, fraction) = match decimal {
        Some(i) if (2..=3).contains(&(token.len() - i)) => (&token[..i], Some(&token[i + 1..])),
        Some(_) => return None,
        None => (token, None),
    };
    let mut grouped = integer.split(['.', ',']);
    let mut number = grouped.next()?.to_owned();
    if let Some(first) = integer.find(['.', ',']) {
        let separator = integer.as_bytes()[first];
        if first > 3
            || decimal.is_some_and(|d| token.as_bytes()[d] == separator)
            || integer
                .bytes()
                .any(|c| !c.is_ascii_digit() && c != separator)
        {
            return None;
        }
        for group in grouped {
            if group.len() != 3 {
                return None;
            }
            number.push_str(group);
        }
    }
    if let Some(fraction) = fraction {
        number.push('.');
        number.push_str(fraction);
    }
    let value: f64 = number.parse().ok()?;
    value
        .is_finite()
        .then_some(if negative { -value } else { value })
}

fn complete(text: &str) -> Option<bool> {
    let lower = normalized(text);
    if let Some(i) = lower.find('%') {
        let raw = lower[..i].trim_end();
        let first = raw
            .rfind(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
            .map_or(0, |pos| pos + raw[pos..].chars().next().unwrap().len_utf8());
        let value: f64 = raw[first..].replace(',', ".").parse().ok()?;
        return (0.0..=100.).contains(&value).then_some(value == 100.);
    }
    match lower.trim_end_matches(['.', '!']) {
        "done" | "finished" | "complete" | "completed" => Some(true),
        "" => None,
        _ => Some(false),
    }
}

fn differs(a: &[u8; 3], b: &[u8; 3], tolerance: u8) -> bool {
    (0..3).any(|i| a[i].abs_diff(b[i]) > tolerance)
}

impl Detector {
    pub fn new(rule: Rule, confirmations: u8, cooldown: Duration) -> Self {
        Self {
            rule,
            confirmations: confirmations.max(1),
            cooldown,
            last_alert: None,
            image: None,
            text: None,
            candidate: String::new(),
            streak: 0,
            misses: 0,
            latched: false,
        }
    }

    pub fn interrupt(&mut self) {
        self.streak = 0;
        self.misses = 0;
    }

    pub fn observe(&mut self, frame: &RgbImage, text: &str, now: Duration) -> Reading {
        let words = normalized(text);
        let pixels = frame.as_raw().as_chunks::<3>().0;
        let (value, matched) = match &self.rule {
            Rule::Picture { changed_percent } => match &self.image {
                Some(baseline) if baseline.dimensions() == frame.dimensions() => {
                    let before = baseline.as_raw().as_chunks::<3>().0;
                    let changed = pixels
                        .iter()
                        .zip(before)
                        .filter(|(a, b)| differs(a, b, 24))
                        .count();
                    let percent = 100. * changed as f32 / pixels.len() as f32;
                    (
                        format!("{percent:.1}% changed"),
                        Some(percent >= *changed_percent),
                    )
                }
                _ => {
                    self.image = Some(frame.clone());
                    ("Baseline captured".into(), Some(false))
                }
            },
            Rule::Text if !words.is_empty() => {
                let baseline = self.text.get_or_insert_with(|| words.clone());
                if self.candidate != words {
                    self.candidate.clone_from(&words);
                    self.streak = 0;
                }
                (
                    if baseline == &words {
                        "Baseline text"
                    } else {
                        "Different text"
                    }
                    .into(),
                    Some(baseline != &words),
                )
            }
            Rule::Text => ("No text detected".into(), None),
            Rule::Contains(needle) => {
                let found = !needle.trim().is_empty() && words.contains(&normalized(needle));
                (
                    if found {
                        "Text found"
                    } else {
                        "Text not found"
                    }
                    .into(),
                    Some(found),
                )
            }
            Rule::Below(limit) => match amount(text) {
                Some(n) => (format!("{n:.2}  •  limit {limit:.2}"), Some(n < *limit)),
                None => ("Select one readable number".into(), None),
            },
            Rule::Color {
                rgb,
                tolerance,
                percent,
            } => {
                let hits = pixels
                    .iter()
                    .filter(|p| !differs(p, rgb, *tolerance))
                    .count();
                let coverage = 100. * hits as f32 / pixels.len() as f32;
                (
                    format!("{coverage:.1}% color match"),
                    Some(coverage >= *percent),
                )
            }
            Rule::Complete => {
                let done = complete(text);
                (
                    match done {
                        Some(true) => "Complete",
                        Some(false) => "In progress",
                        None => "No clear progress reading",
                    }
                    .into(),
                    done,
                )
            }
        };
        let mut alert = false;
        let status = match matched {
            None => {
                self.streak = 0;
                self.misses = 0;
                "Waiting for a clear reading".into()
            }
            Some(false) => {
                self.streak = 0;
                self.misses = self.misses.saturating_add(1);
                if self.misses >= self.confirmations {
                    self.latched = false;
                }
                if self.latched { "Rearming" } else { "Watching" }.into()
            }
            Some(true) => {
                self.misses = 0;
                self.streak = self.streak.saturating_add(1);
                let remaining = self
                    .last_alert
                    .map(|t| self.cooldown.saturating_sub(now.saturating_sub(t)))
                    .unwrap_or_default();
                if self.latched {
                    "Already alerted • waiting for reset".into()
                } else if self.streak < self.confirmations {
                    format!("Confirming {} of {}", self.streak, self.confirmations)
                } else if !remaining.is_zero() {
                    format!("Cooldown • {} s", remaining.as_secs().max(1))
                } else {
                    alert = true;
                    self.last_alert = Some(now);
                    self.streak = 0;
                    match &self.rule {
                        Rule::Picture { .. } => self.image = Some(frame.clone()),
                        Rule::Text => self.text = Some(words),
                        _ => self.latched = true,
                    }
                    "Alert triggered".into()
                }
            }
        };
        Reading {
            value,
            status,
            alert,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn currency_is_not_confused_with_thousands_or_several_values() {
        assert_eq!(amount("Price $1,234.56"), Some(1234.56));
        assert_eq!(amount("1.234,56 €"), Some(1234.56));
        assert_eq!(amount("$1,299"), Some(1299.));
        assert_eq!(amount("-$499,95"), Some(-499.95));
        assert_eq!(amount("499 699"), None);
        assert_eq!(amount("1,20,30"), None);
        assert_eq!(amount("No price"), None);
    }

    #[test]
    fn threshold_strictly_below_debounced_latched_and_rate_limited() {
        let mut d = Detector::new(Rule::Below(500.), 2, Duration::from_secs(10));
        let mut tick = |s: &str, t| {
            d.observe(&RgbImage::new(1, 1), s, Duration::from_secs(t))
                .alert
        };
        assert!(!tick("$500", 0));
        assert!(!tick("$499", 1));
        assert!(!tick("", 2));
        assert!(!tick("$499", 3));
        assert!(tick("$499", 4));
        assert!(!tick("$498", 5));
        assert!(!tick("$501", 6));
        assert!(!tick("$501", 7));
        assert!(!tick("$499", 8));
        assert!(!tick("$499", 9));
        assert!(tick("$499", 14));
        assert!(!tick("$498", 35));
    }

    #[test]
    fn text_must_settle_and_completion_must_be_unambiguous() {
        let mut d = Detector::new(Rule::Text, 2, Duration::ZERO);
        let mut tick = |s| d.observe(&RgbImage::new(1, 1), s, Duration::ZERO).alert;
        assert!(!tick("Queued"));
        assert!(!tick("QUEUED "));
        assert!(!tick("Running"));
        assert!(!tick("Done"));
        assert!(tick("done"));
        assert!(!tick("Done"));
        assert_eq!(complete("Loading 99.5 %"), Some(false));
        assert_eq!(complete("Stage 2: 100 %"), Some(true));
        assert_eq!(complete("Not completed"), Some(false));
        assert_eq!(complete("Done!"), Some(true));
        assert_ne!(complete("1100%"), Some(true));
    }

    #[test]
    fn picture_and_color_thresholds_use_the_selected_pixels() {
        let mut frame = RgbImage::from_pixel(10, 10, Rgb([30; 3]));
        let mut picture = Detector::new(
            Rule::Picture {
                changed_percent: 5.,
            },
            1,
            Duration::ZERO,
        );
        let mut color = Detector::new(
            Rule::Color {
                rgb: [0, 210, 0],
                tolerance: 10,
                percent: 5.,
            },
            1,
            Duration::ZERO,
        );
        assert!(!picture.observe(&frame, "", Duration::ZERO).alert);
        for x in 0..4 {
            frame[(x, 0)] = Rgb([0, 200, 0]);
        }
        assert!(!picture.observe(&frame, "", Duration::ZERO).alert);
        assert!(!color.observe(&frame, "", Duration::ZERO).alert);
        frame[(4, 0)] = Rgb([0, 205, 0]);
        assert!(picture.observe(&frame, "", Duration::ZERO).alert);
        assert!(color.observe(&frame, "", Duration::ZERO).alert);
        assert!(!picture.observe(&frame, "", Duration::ZERO).alert);
    }
}
