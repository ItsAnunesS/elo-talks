//! Only bounded, metadata-free 64px PNGs cross the native avatar boundary.
use base64::Engine;
pub fn base64_decode(value: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(value)
        .unwrap_or_default()
}
pub fn base64_encode(value: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(value)
}
pub fn encode(pixels: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(pixels.len() == 64 * 64 * 4, "Invalid image pixels");
    let mut bytes = vec![];
    {
        let mut encoder = png::Encoder::new(&mut bytes, 64, 64);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(pixels)?;
    }
    Ok(bytes)
}
pub fn decode(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > 32 * 1024 || bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_limits(png::Limits { bytes: 64 * 1024 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    if reader.info().width != 64 || reader.info().height != 64 {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let pixels = match frame.color_type {
        png::ColorType::Rgba => buffer[..frame.buffer_size()].to_vec(),
        png::ColorType::Rgb => buffer[..frame.buffer_size()]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        _ => return None,
    };
    (pixels.len() == 64 * 64 * 4).then_some(pixels)
}
#[cfg(test)]
mod tests {
    #[test]
    fn bounded_png_roundtrip() {
        let pixels = vec![127; 64 * 64 * 4];
        let png = super::encode(&pixels).unwrap();
        assert_eq!(super::decode(&png), Some(pixels));
        assert!(super::decode(b"not an image").is_none());
        assert!(super::decode(&vec![0; 32769]).is_none());
    }
}
