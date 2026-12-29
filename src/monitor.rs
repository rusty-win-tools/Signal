use crate::desktop::{self, Alerts, Region};
use anyhow::{Context as _, Result, ensure};
use image::{RgbImage, imageops};
use pulse_ui::{
    Latest,
    egui::{ColorImage, Context},
    native,
};
use signal::{
    detector::{Detector, Rule},
    ocr::{Apartment, Reader},
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub struct Settings {
    pub region: Region,
    pub rule: Rule,
    pub language: String,
    pub interval: u64,
    pub confirmations: u8,
    pub cooldown: u64,
    pub sound: bool,
    pub minimize: bool,
}

#[derive(Clone)]
pub struct Alert {
    pub clock: String,
    pub summary: String,
    pub detail: String,
    pub notified: bool,
}

pub struct Snapshot {
    pub image: Arc<ColorImage>,
    pub clock: String,
    pub count: u64,
    pub value: String,
    pub status: String,
    pub text: String,
    pub language: String,
}

pub enum Update {
    Covered,
    Sample(Snapshot),
}

pub struct Watch {
    pub once: bool,
    pub updates: Arc<Latest<Update>>,
    pub alerts: Arc<Latest<VecDeque<Alert>>>,
    cancelled: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<()>>>,
}

impl Watch {
    pub fn start(
        ctx: &Context,
        hwnd: isize,
        settings: Settings,
        once: bool,
        history: VecDeque<Alert>,
    ) -> Result<Self> {
        let updates = Latest::new(ctx);
        let alerts = Latest::new(ctx);
        let events = alerts.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let output = updates.clone();
        let ctx = ctx.clone();
        let worker = thread::Builder::new()
            .name("Region reader".into())
            .spawn(move || {
                let result = run(hwnd, settings, once, history, &flag, &output, &events);
                if once || result.is_err() {
                    native::activate(hwnd);
                }
                ctx.request_repaint();
                result
            })?;
        Ok(Self {
            once,
            updates,
            alerts,
            cancelled,
            worker: Some(worker),
        })
    }

    pub fn stop(&self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }

    pub fn stopping(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn finished(&mut self) -> Option<Result<()>> {
        if self.worker.as_ref()?.is_finished() {
            Some(
                self.worker
                    .take()?
                    .join()
                    .ok()
                    .context("The region reader stopped unexpectedly")
                    .and_then(|r| r),
            )
        } else {
            None
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn preview(frame: &RgbImage) -> Arc<ColorImage> {
    let (w, h) = frame.dimensions();
    let scale = (720. / w as f32).min(340. / h as f32);
    let make = |img: &RgbImage| {
        Arc::new(ColorImage::from_rgb(
            [img.width() as _, img.height() as _],
            img.as_raw(),
        ))
    };
    if scale >= 1. {
        make(frame)
    } else {
        make(&imageops::resize(
            frame,
            ((w as f32 * scale) as u32).max(1),
            ((h as f32 * scale) as u32).max(1),
            imageops::FilterType::Nearest,
        ))
    }
}

fn run(
    hwnd: isize,
    settings: Settings,
    once: bool,
    mut history: VecDeque<Alert>,
    flag: &AtomicBool,
    output: &Latest<Update>,
    events: &Latest<VecDeque<Alert>>,
) -> Result<()> {
    desktop::use_physical_pixels();
    let stopped = || flag.load(Ordering::Acquire);
    let _apartment = settings
        .rule
        .uses_ocr()
        .then(Apartment::enter)
        .transpose()?;
    let reader = settings
        .rule
        .uses_ocr()
        .then(|| Reader::new(&settings.language))
        .transpose()?;
    let language = reader
        .as_ref()
        .map(Reader::tag)
        .transpose()?
        .unwrap_or_default();
    let mut detector = Detector::new(
        settings.rule.clone(),
        settings.confirmations,
        Duration::from_secs(settings.cooldown),
    );
    if (once || settings.minimize) && !stopped() {
        desktop::minimize(hwnd);
        thread::park_timeout(Duration::from_millis(400));
    }
    let mut alerts = (!once).then(|| Alerts::new(hwnd));
    let started = Instant::now();
    let mut count = 0;
    while !stopped() {
        if settings.region.covered(hwnd) {
            ensure!(
                !once,
                "Signal covers the selected area. Move this window and try again."
            );
            detector.interrupt();
            output.post(Update::Covered);
            thread::park_timeout(Duration::from_millis(500));
            continue;
        }
        let frame = settings.region.capture()?;
        let text = reader
            .as_ref()
            .map(|reader| reader.read(&frame))
            .transpose()?
            .unwrap_or_default();
        if stopped() {
            break;
        }
        let reading = detector.observe(&frame, &text, started.elapsed());
        let clock = desktop::clock();
        count += 1;
        if reading.alert
            && !stopped()
            && let Some(alerts) = &mut alerts
        {
            let summary = settings.rule.alert();
            let notified = alerts.fire(summary, settings.sound);
            history.push_front(Alert {
                clock: clock.clone(),
                summary: summary.into(),
                detail: reading.value.clone(),
                notified,
            });
            history.truncate(50);
            events.post(history.clone());
        }
        let snapshot = Snapshot {
            image: preview(&frame),
            clock,
            count,
            value: reading.value,
            status: if once {
                "One-time preview".into()
            } else {
                reading.status
            },
            text,
            language: language.clone(),
        };
        output.post(Update::Sample(snapshot));
        if once {
            break;
        }
        thread::park_timeout(Duration::from_secs(settings.interval));
    }
    Ok(())
}
