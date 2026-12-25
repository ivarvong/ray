//! Our files opened by other people's decoders: Python's zlib and ffmpeg.
use look::image::{master, png, Depth};
use look::sensor::Picture;
use spectra::{Frame, Rng};
use std::io::Write;
use std::process::{Command, Stdio};

fn pipe(cmd: &str, args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut c = Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let mut stdin = c.stdin.take().unwrap();
    let data = input.to_vec();
    let feed = std::thread::spawn(move || stdin.write_all(&data));
    let out = c.wait_with_output().unwrap();
    let _ = feed.join();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// Whether `tool` is here. Without it a test is skipped and says so; a build
/// server (`CI` is set) has to have it.
fn have(tool: &str, ask: &str) -> bool {
    let here = Command::new(tool).arg(ask).output().is_ok_and(|o| o.status.success());
    assert!(here || std::env::var_os("CI").is_none(), "{tool} is not here");
    if !here {
        eprintln!("skipped: this test needs {tool}");
    }
    here
}

#[test]
fn zlib_round_trips() {
    if !have("python3", "--version") {
        return;
    }
    let mut rng = Rng::new(0, 0, 0, 0);
    let noise: Vec<u8> = (0..200_000).map(|_| rng.next_u64() as u8).collect();
    let mut walk: Vec<u8> = Vec::new();
    while walk.len() < 700_000 {
        let (v, n) = (rng.next_u64() as u8 % 7, 1 + rng.next_u64() as usize % 600);
        walk.extend(std::iter::repeat_n(v, n));
        walk.push(rng.next_u64() as u8)
    }
    let text: Vec<u8> = include_bytes!("../src/deflate.rs").repeat(20);
    for data in [vec![], vec![7], vec![0; 300_000], noise, walk, text] {
        let z = look::deflate::zlib(&data);
        assert!(pipe("python3", &["-c", "import sys,zlib;sys.stdout.buffer.write(zlib.decompress(sys.stdin.buffer.read()))"], &z) == data, "{} bytes", data.len());
        assert!(z.len() <= data.len() + data.len() / 500 + 64, "{} -> {}", data.len(), z.len());
    }
}

#[test]
fn png_reads_back_exactly() {
    if !have("ffmpeg", "-version") {
        return;
    }
    let (w, h) = (131, 77);
    let rgb: Vec<[f32; 3]> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
            [x, y, x * y]
        })
        .collect();
    let p = Picture { width: w, height: h, rgb };
    let args =
        |f| ["-v", "error", "-f", "png_pipe", "-i", "-", "-f", "rawvideo", "-pix_fmt", f, "-"];
    let raw = pipe("ffmpeg", &args("rgb48le"), &png(&p, Depth::Sixteen));
    for (i, b) in raw.chunks_exact(2).enumerate() {
        assert_eq!(
            u16::from_le_bytes([b[0], b[1]]),
            (f64::from(p.rgb[i / 3][i % 3]) * 65535.0).round() as u16
        )
    }
    let raw = pipe("ffmpeg", &args("rgb24"), &png(&p, Depth::Eight));
    for (i, &b) in raw.iter().enumerate() {
        assert!((f32::from(b) - p.rgb[i / 3][i % 3] * 255.0).abs() <= 1.01)
    }
}

#[test]
fn exr_reads_back_exactly() {
    if !have("ffmpeg", "-version") {
        return;
    }
    let (w, h) = (97, 50);
    let mut rng = Rng::new(2, 0, 0, 0);
    let xyz: Vec<[f32; 3]> = (0..w * h)
        .map(|i| {
            if i == 5 {
                [1.5e9, 1.6e9, 1.7e9]
            } else {
                std::array::from_fn(|_| (rng.f64() * 100.0) as f32)
            }
        })
        .collect();
    let f = Frame { width: w, height: h, variance_y: vec![0.25; w * h], xyz, samples: 4 };
    std::fs::write(std::env::temp_dir().join("look-test.exr"), master(&f)).unwrap();
    let path = std::env::temp_dir().join("look-test.exr");
    let raw = pipe(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            path.to_str().unwrap(),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gbrpf32le",
            "-",
        ],
        &[],
    );
    let v: Vec<f32> =
        raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    assert_eq!(v.len(), w * h * 3);
    let m = look::color::Primaries::AcesCg.from_xyz_adapted();
    for i in 0..w * h {
        let want = look::color::mul(&m, f.xyz[i].map(f64::from)).map(|v| v as f32);
        assert_eq!([v[2 * w * h + i], v[i], v[w * h + i]], want);
    }
}

#[test]
fn clips_keep_colour_and_length() {
    if !have("ffmpeg", "-version") {
        return;
    }
    use look::clip::{Clip, Codec};
    let dir = std::env::temp_dir();
    let (mov, mp4) = (dir.join("look-test.mov"), dir.join("look-test.mp4"));
    let (w, h, n) = (128, 64, 12);
    // Four flat patches; saturated ones expose a wrong YUV matrix.
    let patches = [[0.5, 0.5, 0.5], [0.8, 0.2, 0.2], [0.2, 0.7, 0.3], [0.1, 0.3, 0.8]];
    let p = Picture { width: w, height: h, rgb: (0..w * h).map(|i| patches[i % w / 32]).collect() };
    let mut c = Clip::create(w, h, 24, &[(Codec::ProRes, &mov), (Codec::H264, &mp4)]).unwrap();
    for _ in 0..n {
        c.push(&p).unwrap()
    }
    c.finish().unwrap();
    for file in [&mov, &mp4] {
        let f = file.to_str().unwrap();
        let info = String::from_utf8(pipe(
            "ffprobe",
            &[
                "-v",
                "error",
                "-count_frames",
                "-show_entries",
                "stream=nb_read_frames,color_space,color_transfer,color_range,r_frame_rate,pix_fmt",
                "-of",
                "default=nk=0:nw=1",
                f,
            ],
            &[],
        ))
        .unwrap();
        for want in
            ["nb_read_frames=12", "color_space=bt709", "color_transfer=bt709", "r_frame_rate=24/1"]
        {
            assert!(info.contains(want), "{f}: {info}")
        }
        let raw = pipe(
            "ffmpeg",
            &[
                "-v",
                "error",
                "-i",
                f,
                "-frames:v",
                "1",
                "-vf",
                "scale=in_color_matrix=bt709:in_range=tv",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb48le",
                "-",
            ],
            &[],
        );
        for (k, want) in patches.iter().enumerate() {
            let at = (32 * w + 32 * k + 16) * 6;
            for (j, v) in want.iter().enumerate() {
                let got =
                    f32::from(u16::from_le_bytes([raw[at + 2 * j], raw[at + 2 * j + 1]])) / 65535.0;
                assert!((got - v).abs() < 0.012, "{f} patch {k} channel {j}: {got} vs {v}");
            }
        }
    }
}
