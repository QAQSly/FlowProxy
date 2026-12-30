use std::fs::File;
use std::io::{BufReader, BufWriter};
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

    // 当启用 embed-core 时，在编译期把 core/mihomo.exe 用 gzip 最高级别压缩进 OUT_DIR，大幅减小最终 EXE 体积
    if std::env::var_os("CARGO_FEATURE_EMBED_CORE").is_some() {
        let src = Path::new("core/mihomo.exe");
        println!("cargo:rerun-if-changed=core/mihomo.exe");
        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
        let dst = Path::new(&out_dir).join("mihomo.exe.gz");

        let input = File::open(src)
            .expect("embed-core feature enabled, but core/mihomo.exe was not found");
        let mut reader = BufReader::new(input);
        let output = File::create(&dst).expect("failed to create OUT_DIR/mihomo.exe.gz");
        let mut encoder = flate2::write::GzEncoder::new(
            BufWriter::new(output),
            flate2::Compression::best(),
        );
        std::io::copy(&mut reader, &mut encoder).expect("failed to gzip core/mihomo.exe");
        encoder.finish().expect("failed to finalize gzip stream");
    }
}
