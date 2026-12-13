//! Run with cargo run --release --locked --example profile.
//! This measures the production codec, excluding WebView, disk and IPC.
#[allow(dead_code)]
#[path = "../src/files.rs"]
mod files;
type ResultCode<T> = Result<T, &'static str>;

use std::{hint::black_box, time::Instant};

fn roundtrip(bytes: &[u8]) -> Vec<u8> {
    let (text, format) = files::decode(black_box(bytes)).expect("fixture");
    black_box(format.file_bytes(&text).expect("encode"))
}

fn report(size: usize) {
    let source = "é\r\n".repeat(size / 4).into_bytes();
    assert_eq!(roundtrip(&source), source);
    for _ in 0..10 {
        black_box(roundtrip(&source));
    }
    let mut samples = [0u128; 101];
    for n in &mut samples {
        let start = Instant::now();
        drop(roundtrip(&source));
        *n = start.elapsed().as_nanos();
    }
    samples.sort_unstable();
    println!("{size},{},{}", samples[50], samples[95]);
}

fn check_codec() {
    for case in ["\u{feff}A\r\nB", "\u{feff}\u{feff}A\r\nB"] {
        assert_eq!(roundtrip(case.as_bytes()), case.as_bytes());
    }
    let edge = format!("\u{feff}\u{feff}{}", "a".repeat(files::LIMIT - 6));
    assert_eq!(roundtrip(edge.as_bytes()), edge.as_bytes());
}

#[test]
fn codec_preserves_external_prefix_and_limit() {
    check_codec();
}

fn main() {
    check_codec();
    println!("bytes,p50_ns,p95_ns");
    for size in [4096, 65536, files::LIMIT] {
        report(size);
    }
}
