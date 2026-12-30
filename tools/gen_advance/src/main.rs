use fontdue::{Font, FontSettings};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("input TTF path");
    let output = args.next().expect("output .bin path");
    let px: f32 = args.next().map(|s| s.parse().expect("px")).unwrap_or(256.0);
    let bytes = std::fs::read(&input).expect("read TTF");
    let font = Font::from_bytes(&bytes[..], FontSettings::default()).expect("parse TTF");
    let mut out = Vec::with_capacity(131072);
    for cp in 0u32..0x10000 {
        let advance = char::from_u32(cp)
            .map(|ch| font.metrics(ch, px).advance_width.round())
            .unwrap_or(0.0);
        let value = advance.clamp(0.0, u16::MAX as f32) as u16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(&output, &out).expect("write table");
    println!("wrote {} bytes to {}", out.len(), output);
}
