//! Writes the app icon PNGs into ./assets. Run: cargo run -p gbackup-app --example mkicon
#[path = "../src/logo.rs"]
mod logo;

fn main() {
    for size in [1024u32, 512, 256, 192, 128, 64, 32, 16] {
        let path = format!("assets/icon-{size}.png");
        let file = std::fs::File::create(&path).expect("create png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&logo::render(size)).unwrap();
        println!("{path}");
    }
}
