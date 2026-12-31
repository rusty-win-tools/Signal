use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rusty_signal_engine::{
    bridge::Context,
    desktop::{self, Region},
    detector::Rule,
    monitor::{Alert, Settings, Snapshot, Update, Watch},
    native::{self, PauseKey},
    ocr,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Condition {
    Image {
        percent: f32,
    },
    Text,
    Contains {
        phrase: String,
    },
    Below {
        limit: f64,
    },
    Color {
        rgb: [u8; 3],
        tolerance: u8,
        percent: f32,
    },
    Complete,
}

impl Condition {
    fn rule(self) -> Result<Rule> {
        let percent_ok = |p| (0.1..=100.).contains(&p);
        match self {
            Self::Image { percent } if percent_ok(percent) => Ok(Rule::Picture {
                changed_percent: percent,
            }),
            Self::Text => Ok(Rule::Text),
            Self::Contains { phrase }
                if !phrase.trim().is_empty() && phrase.chars().count() <= 256 =>
            {
                Ok(Rule::Contains(phrase))
            }
            Self::Below { limit } if limit.abs() <= 1e12 => Ok(Rule::Below(limit)),
            Self::Color {
                rgb,
                tolerance,
                percent,
            } if percent_ok(percent) && tolerance <= 150 => Ok(Rule::Color {
                rgb,
                tolerance,
                percent,
            }),
            Self::Complete => Ok(Rule::Complete),
            _ => bail!("Check the selected rule, percentage, or phrase."),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    rule: Condition,
    language: String,
    interval: u64,
    confirmations: u8,
    cooldown: u64,
    sound: bool,
    minimize: bool,
}

impl Options {
    fn settings(self, region: Region) -> Result<Settings> {
        ensure!(
            (1..=300).contains(&self.interval)
                && (1..=10).contains(&self.confirmations)
                && self.cooldown <= 3600,
            "Check the sampling and alert timing."
        );
        ensure!(
            self.language.len() < 96,
            "Choose an installed OCR language."
        );
        Ok(Settings {
            region,
            rule: self.rule.rule()?,
            language: self.language,
            interval: self.interval,
            confirmations: self.confirmations,
            cooldown: self.cooldown,
            sound: self.sound,
            minimize: self.minimize,
        })
    }
}

#[derive(Default)]
pub struct Engine {
    hwnd: isize,
    host: u32,
    region: Option<Region>,
    selection: u64,
    allowed: bool,
    context: Context,
    hotkey: Option<PauseKey>,
    watch: Option<Arc<Mutex<Watch>>>,
    history: VecDeque<Alert>,
    paused: bool,
    covered: bool,
}

fn sample_json(snapshot: Snapshot) -> Value {
    json!({"size":snapshot.image.size,"pixels":STANDARD.encode(&snapshot.image.bgra),
        "clock":snapshot.clock,"count":snapshot.count,"value":snapshot.value,"status":snapshot.status,
        "text":snapshot.text,"language":snapshot.language})
}

impl Engine {
    fn check_region(&self, request: &Value) -> Result<Region> {
        ensure!(
            request["selection"].as_u64() == Some(self.selection),
            "Review the current selection first."
        );
        self.region.context("Pick a region first.")
    }

    fn clear_region(&mut self) {
        self.allowed = false;
        self.region = None;
        self.selection = self.selection.wrapping_add(1);
        self.paused = false;
        self.covered = false;
    }

    fn accept_selection(&mut self, selected: Option<Region>, hwnd: isize, host: u32) -> bool {
        let Some(region) = selected else {
            return false;
        };
        self.clear_region();
        self.hwnd = hwnd;
        self.host = host;
        self.region = Some(region);
        true
    }

    fn stop(&mut self) {
        if let Some(watch) = &self.watch {
            watch.lock().unwrap().stop();
        }
        self.hotkey = None;
    }

    fn poll(&mut self) -> Value {
        let mut response = json!({});
        let mut once = false;
        let mut stopping = false;
        if let Some(watch) = &self.watch {
            let mut active = watch.lock().unwrap();
            once = active.once;
            let done = active.finished();
            stopping = active.stopping();
            if stopping {
                self.paused = !once;
                self.covered = false;
            }
            if self.allowed && (self.context.changed() || done.is_some()) {
                if let Some(alerts) = active.alerts.take() {
                    self.history = alerts;
                    response["alerts"] = Value::Array(self.history.iter().map(|item| json!({
                        "clock":item.clock,"summary":item.summary,"detail":item.detail,"notified":item.notified
                    })).collect());
                }
                if !stopping && let Some(update) = active.updates.take() {
                    match update {
                        Update::Covered => self.covered = true,
                        Update::Sample(snapshot) => {
                            self.covered = false;
                            response["sample"] = sample_json(snapshot);
                        }
                    }
                }
            }
            drop(active);
            if let Some(outcome) = done {
                self.hotkey = None;
                self.watch = None;
                self.covered = false;
                if let Err(e) = outcome {
                    self.allowed = false;
                    response["error"] = json!(format!("Stopped: {e:#}"));
                }
            }
        }
        response["state"] = json!({
            "region":self.region.map(Region::label),"selection":self.selection,"allowed":self.allowed,
            "active":self.watch.is_some(),"once":once,"stopping":stopping,"paused":self.paused,
            "covered":self.covered,"hotkey":self.hotkey.is_some()
        });
        response
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        match request["op"].as_str() {
            Some("status") => {}
            Some("languages") => return Ok(json!(ocr::languages()?)),
            Some("pick") => {
                ensure!(self.watch.is_none(), "Pause the watch before picking.");
                ensure!(request["confirmed"] == true, "Choose Pick region first.");
                let hwnd = serde_json::from_value(request["hwnd"].clone())?;
                let host = serde_json::from_value(request["host"].clone())?;
                ensure!(
                    native::valid_window(hwnd, host),
                    "Signal window is unavailable."
                );
                let selected = desktop::pick(hwnd);
                native::activate(hwnd);
                let changed = self.accept_selection(selected?, hwnd, host);
                let mut response = self.poll();
                response["picked"] = json!(changed);
                return Ok(response);
            }
            Some("consent") => {
                self.check_region(request)?;
                let allow = request["allow"]
                    .as_bool()
                    .context("Review the capture permission.")?;
                if !allow {
                    self.stop();
                }
                self.allowed = allow;
            }
            Some("start") => {
                ensure!(self.watch.is_none(), "A watch is already running.");
                ensure!(
                    self.allowed && request["confirmed"] == true,
                    "Allow local capture of the selected region, then choose Preview or Start."
                );
                let region = self.check_region(request)?;
                let once = request["once"]
                    .as_bool()
                    .context("Choose preview or continuous watch.")?;
                let options: Options = serde_json::from_value(request["options"].clone())?;
                let settings = options.settings(region)?;
                ensure!(
                    native::valid_window(self.hwnd, self.host),
                    "Pick a new region."
                );
                let watch = Arc::new(Mutex::new(Watch::start(
                    &self.context,
                    self.hwnd,
                    settings,
                    once,
                    self.history.clone(),
                )?));
                if !once {
                    self.hotkey = PauseKey::register(self.hwnd, Arc::downgrade(&watch)).ok();
                }
                self.watch = Some(watch);
                self.paused = false;
                self.covered = false;
            }
            Some("pause") => self.stop(),
            Some("forget") => {
                ensure!(
                    request["confirmed"] == true,
                    "Confirm clearing the watch and readings."
                );
                self.stop();
                self.watch = None;
                self.history.clear();
                self.clear_region();
            }
            _ => bail!("Unknown watch action."),
        }
        Ok(self.poll())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_signal_engine::{bridge::ColorImage, detector::Detector};
    use std::time::Duration;

    #[test]
    fn neither_a_stale_selection_nor_an_unapproved_start_can_sample() {
        let mut engine = Engine::default();
        assert!(
            engine
                .handle(&json!({"op":"start","once":true,"selection":0}))
                .is_err()
        );
        engine.clear_region();
        assert!(
            engine
                .handle(&json!({"op":"consent","selection":0,"allow":true}))
                .is_err()
        );
        assert!(!engine.allowed && engine.watch.is_none());
        assert!(engine.handle(&json!({"op":"forget"})).is_err());
        assert!(engine.handle(&json!({"op":"pick"})).is_err());
    }

    #[test]
    fn cancelled_picker_leaves_previous_review_and_consent_untouched() {
        let mut engine = Engine {
            selection: 4,
            hwnd: 123,
            host: 22,
            allowed: true,
            paused: true,
            ..Default::default()
        };
        assert!(!engine.accept_selection(None, 124, 23));
        assert!(engine.allowed && engine.paused);
        assert_eq!((engine.selection, engine.hwnd, engine.host), (4, 123, 22));
        assert!(
            engine
                .handle(&json!({"op":"start","selection":4,"once":true}))
                .unwrap_err()
                .to_string()
                .contains("choose Preview")
        );
    }

    #[test]
    fn confirmed_forget_discards_alerts_and_revokes_permission() {
        let mut engine = Engine {
            allowed: true,
            paused: true,
            ..Default::default()
        };
        engine.history.push_back(Alert {
            clock: "12:00".into(),
            summary: "Text found".into(),
            detail: "".into(),
            notified: false,
        });
        let data = engine
            .handle(&json!({"op":"forget","confirmed":true}))
            .unwrap();
        assert!(engine.history.is_empty());
        assert_eq!(data["state"]["allowed"], false);
        assert!(!engine.paused);
    }

    #[test]
    fn wire_rules_validate_thresholds_and_feed_the_real_detector() {
        let rule = |value| serde_json::from_value::<Condition>(value).unwrap().rule();
        assert!(rule(json!({"kind":"image","percent":0})).is_err());
        assert!(rule(json!({"kind":"contains","phrase":"  "})).is_err());
        let rule = rule(json!({"kind":"contains","phrase":"ready NOW"})).unwrap();
        let mut detector = Detector::new(rule, 2, Duration::ZERO);
        let frame = image::RgbImage::new(1, 1);
        assert!(
            !detector
                .observe(&frame, "Ready   now", Duration::ZERO)
                .alert
        );
        assert!(
            detector
                .observe(&frame, "READY NOW", Duration::from_secs(1))
                .alert
        );
    }

    #[test]
    fn preview_converts_rgb_to_winui_bgra_without_changing_pixel_order() {
        let image = ColorImage::from_rgb([2, 1], &[200, 1, 5, 10, 19, 220]);
        assert_eq!(image.bgra, [5, 1, 200, 255, 220, 19, 10, 255]);
    }
}
