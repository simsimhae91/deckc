//! Image files (spec/ir.md 3.6, spec/preview.md 3): format from the first bytes, full decode.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
        }
    }
}

/// A decoded image: original bytes and straight (not premultiplied) RGBA pixels.
pub struct Image {
    pub format: Format,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Reads and fully decodes an image, or gives the `image-unreadable` reason.
pub fn load(path: &std::path::Path) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read file: {e}"))?;
    decode(bytes)
}

pub fn decode(bytes: Vec<u8>) -> Result<Image, String> {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)
    } else {
        Err("not a PNG or JPEG file".into())
    }
}

fn decode_png(bytes: Vec<u8>) -> Result<Image, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(&bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().map_err(|e| format!("decode error: {e}"))?;
    let (w, h) = (r.info().width, r.info().height);
    if w == 0 || h == 0 {
        return Err("zero width or height".into());
    }
    let size = r.output_buffer_size().ok_or_else(|| "decode error: image too large".to_string())?;
    let mut buf = vec![0; size];
    let info = r.next_frame(&mut buf).map_err(|e| format!("decode error: {e}"))?;
    // the chunks after the image data up to IEND, with their CRCs (ir.md 3.6: read to the end)
    r.finish().map_err(|e| format!("decode error: {e}"))?;
    let px = (info.width * info.height) as usize;
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf[..px * 4].to_vec(),
        png::ColorType::Rgb => buf[..px * 3].chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..px * 2].chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => buf[..px].iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return Err("decode error: palette was not expanded".into()),
    };
    Ok(Image { format: Format::Png, bytes, width: info.width, height: info.height, rgba })
}

fn decode_jpeg(bytes: Vec<u8>) -> Result<Image, String> {
    let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(&bytes));
    dec.read_info().map_err(|e| format!("decode error: {e}"))?;
    let info = dec.info().ok_or_else(|| "decode error: no image information".to_string())?;
    if info.width == 0 || info.height == 0 {
        return Err("zero width or height".into());
    }
    if info.pixel_format == jpeg_decoder::PixelFormat::CMYK32 {
        return Err("CMYK or YCCK JPEG".into());
    }
    let data = dec.decode().map_err(|e| format!("decode error: {e}"))?;
    let rgba: Vec<u8> = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => data.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        jpeg_decoder::PixelFormat::L8 => data.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        jpeg_decoder::PixelFormat::L16 => data.chunks(2).flat_map(|c| [c[0], c[0], c[0], 255]).collect(),
        jpeg_decoder::PixelFormat::CMYK32 => unreachable!(),
    };
    let need = info.width as usize * info.height as usize * 4;
    if rgba.len() < need {
        return Err("decode error: short pixel data".into());
    }
    Ok(Image { format: Format::Jpeg, bytes, width: info.width as u32, height: info.height as u32, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speaker() -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/speaker.png")).unwrap()
    }

    #[test]
    fn png_is_read_to_the_end() {
        assert!(decode(speaker()).is_ok());
        // the last chunk (IEND) with a wrong CRC: the pixels decode, the file does not
        let mut bad = speaker();
        let n = bad.len();
        assert_eq!(&bad[n - 12..n - 4], b"\0\0\0\0IEND");
        bad[n - 1] ^= 0xFF;
        assert!(decode(bad).is_err());
        // no IEND at all
        let mut cut = speaker();
        cut.truncate(n - 12);
        assert!(decode(cut).is_err());
    }
}
