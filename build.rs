use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

fn main() {
    #[cfg(target_os = "windows")]
    {
        if Path::new("assets/app.ico").exists() {
            println!("cargo:rerun-if-changed=assets/app.ico");
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/app.ico");
            let _ = res.compile();
        }
    }

    if std::env::var_os("CARGO_FEATURE_EMBED_CORE").is_some() {
        compress_asset("mihomo.exe");
    }
    if std::env::var_os("CARGO_FEATURE_EMBED_GEOIP").is_some() {
        compress_asset("Country.mmdb");
    }
}

fn compress_asset(name: &str) {
    let src = Path::new("core").join(name);
    println!("cargo:rerun-if-changed={}", src.display());
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR not set");
    let dst = Path::new(&out_dir).join(format!("{name}.gz"));
    let input = File::open(&src).unwrap_or_else(|e| panic!("{}: {e}", src.display()));
    let output = File::create(dst).expect("failed to create compressed asset");
    let mut encoder =
        flate2::write::GzEncoder::new(BufWriter::new(output), flate2::Compression::best());
    let size = std::io::copy(&mut BufReader::new(input), &mut encoder).expect("gzip failed");
    assert!(size > 0, "empty asset: {}", src.display());
    encoder.finish().unwrap().flush().unwrap();
}
