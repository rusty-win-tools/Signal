use std::sync::{Arc, Mutex};

#[path = r"..\..\..\src\desktop.rs"]
pub mod desktop;
#[path = r"..\..\..\src\detector.rs"]
pub mod detector;
#[path = r"..\..\..\src\monitor.rs"]
pub mod monitor;
pub mod native;
#[path = r"..\..\..\src\ocr.rs"]
pub mod ocr;

// Adapt the existing bounded worker to WinUI's BGRA buffers and pull-based transport.
extern crate self as pulse_ui;
extern crate self as signal;
pub use bridge as egui;

pub mod bridge {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[derive(Default, Clone)]
    pub struct Context(Arc<AtomicBool>);

    impl Context {
        pub fn request_repaint(&self) {
            self.0.store(true, Ordering::Release);
        }
        pub fn changed(&self) -> bool {
            self.0.swap(false, Ordering::AcqRel)
        }
    }

    pub struct ColorImage {
        pub size: [usize; 2],
        pub bgra: Vec<u8>,
    }

    impl ColorImage {
        pub fn from_rgb(size: [usize; 2], pixels: &[u8]) -> Self {
            let mut bgra = Vec::with_capacity(size[0] * size[1] * 4);
            for &[r, g, b] in pixels.as_chunks::<3>().0 {
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
            Self { size, bgra }
        }
    }
}

pub struct Latest<T> {
    value: Mutex<Option<T>>,
    ctx: bridge::Context,
}

impl<T> Latest<T> {
    pub fn new(ctx: &bridge::Context) -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(None),
            ctx: ctx.clone(),
        })
    }

    pub fn post(&self, value: T) {
        *self.value.lock().unwrap() = Some(value);
        self.ctx.request_repaint();
    }

    pub fn take(&self) -> Option<T> {
        self.value.lock().unwrap().take()
    }
}
