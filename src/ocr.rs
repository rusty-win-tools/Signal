use anyhow::{Context, Result, ensure};
use image::{GrayImage, RgbImage, imageops};
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

pub struct Apartment;

impl Apartment {
    pub fn enter() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.context("Starting Windows Runtime")?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

const HELP: &str = "Windows OCR unavailable. Install OCR for a language in Windows Settings → Time & language → Language options, then restart.";

pub fn languages() -> Result<Vec<String>> {
    let _apartment = Apartment::enter()?;
    let languages = OcrEngine::AvailableRecognizerLanguages().context(HELP)?;
    let mut tags = Vec::new();
    for language in languages {
        tags.push(language.LanguageTag()?.to_string());
    }
    ensure!(!tags.is_empty(), HELP);
    Ok(tags)
}

pub struct Reader {
    engine: OcrEngine,
    limit: u32,
}

impl Reader {
    pub fn new(tag: &str) -> Result<Self> {
        let engine = if tag.is_empty() {
            OcrEngine::TryCreateFromUserProfileLanguages().or_else(|_| {
                let first = OcrEngine::AvailableRecognizerLanguages()?.GetAt(0)?;
                OcrEngine::TryCreateFromLanguage(&first)
            })
        } else {
            OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&tag.into())?)
        }
        .context(HELP)?;
        Ok(Self {
            engine,
            limit: OcrEngine::MaxImageDimension()?,
        })
    }

    pub fn tag(&self) -> Result<String> {
        Ok(self.engine.RecognizerLanguage()?.LanguageTag()?.to_string())
    }

    pub fn read(&self, pixels: &RgbImage) -> Result<String> {
        let (w, h) = pixels.dimensions();
        ensure!(w > 0 && h > 0 && self.limit >= 64, "Invalid OCR image size");
        let mut gray: GrayImage = imageops::grayscale(pixels);
        // Give small UI text more pixels, while respecting the installed OCR engine's limit.
        let scale =
            (self.limit as f64 / w.max(h) as f64).min(if w < 640 || h < 96 { 2. } else { 1. });
        if scale != 1. {
            gray = imageops::resize(
                &gray,
                ((w as f64 * scale) as u32).max(1),
                ((h as f64 * scale) as u32).max(1),
                imageops::FilterType::Triangle,
            );
        }
        let (w, h) = gray.dimensions();
        if w < 64 || h < 64 {
            let mut padded = GrayImage::from_pixel(w.max(64), h.max(64), gray[(0, 0)]);
            imageops::replace(
                &mut padded,
                &gray,
                (64 - w as i64).max(0) / 2,
                (64 - h as i64).max(0) / 2,
            );
            gray = padded;
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(gray.as_raw())?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            gray.width() as i32,
            gray.height() as i32,
        )?;
        let result = self
            .engine
            .RecognizeAsync(&bitmap)?
            .get()
            .context("Reading pixels with Windows OCR")?;
        let mut lines = Vec::new();
        for line in result.Lines()? {
            lines.push(line.Text()?.to_string());
        }
        Ok(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detector::{Detector, Rule};
    use ab_glyph::{Font, FontRef, ScaleFont, point};
    use image::Rgb;
    use std::{fs, path::Path, time::Duration};

    #[test]
    #[ignore = "Requires the Windows en-US OCR language pack"]
    fn reads_generated_price_and_triggers_threshold_without_screen_access() -> Result<()> {
        let _apartment = Apartment::enter()?;
        let ocr = Reader::new("en-US")?;
        let font =
            fs::read(Path::new(&std::env::var_os("WINDIR").unwrap()).join(r"Fonts\arial.ttf"))?;
        let face = FontRef::try_from_slice(&font)?;
        let mut pixels = RgbImage::from_pixel(208, 64, Rgb([255; 3]));
        let mut x = 12.;
        for ch in "$499.00".chars() {
            let glyph = face
                .glyph_id(ch)
                .with_scale_and_position(43., point(x, 42.));
            x += face.as_scaled(43.).h_advance(glyph.id);
            if let Some(shape) = face.outline_glyph(glyph) {
                let at = shape.px_bounds().min;
                shape.draw(|x, y, coverage| {
                    pixels[(at.x as u32 + x, at.y as u32 + y)] =
                        Rgb([((1. - coverage) * 255.) as u8; 3]);
                });
            }
        }
        let text = ocr.read(&pixels)?;
        assert!(text.contains("499"), "{text:?}");
        let mut detector = Detector::new(Rule::Below(500.), 1, Duration::ZERO);
        assert!(
            detector.observe(&pixels, &text, Duration::ZERO).alert,
            "{text:?}"
        );
        Ok(())
    }
}
