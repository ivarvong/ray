//! Moving pictures: a ProRes master and an H.264 copy that plays on a phone.
//! We make every pixel; ffmpeg only packs them.
use crate::sensor::Picture;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /** 10-bit 4:2:2 HQ, .mov */
    ProRes,
    /** 8-bit 4:2:0, .mp4 */
    H264,
}

/// Frames in, files out. Feed `Picture`s graded for `Display::Rec709`.
pub struct Clip {
    ffmpeg: Child,
    size: (usize, usize),
}

impl Clip {
    pub fn create(
        width: usize,
        height: usize,
        fps: u32,
        files: &[(Codec, &Path)],
    ) -> io::Result<Self> {
        if width % 2 + height % 2 > 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "video needs even width and height",
            ));
        }
        let mut c = Command::new("ffmpeg");
        c.args([
            "-y",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb48le",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            &fps.to_string(),
            "-i",
            "-",
        ]);
        for (codec, path) in files {
            // Say the matrix out loud: ffmpeg would otherwise use the one for SD. `setparams` writes the tags on
            // every frame, since ffmpeg 8 no longer takes them for ProRes from the options below.
            c.args(["-vf", "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int+lanczos,\
                 setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709"]);
            c.args([
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
            ]);
            match codec {
                Codec::ProRes => c.args([
                    "-c:v",
                    "prores_ks",
                    "-profile:v",
                    "3",
                    "-pix_fmt",
                    "yuv422p10le",
                    "-vendor",
                    "apl0",
                ]),
                Codec::H264 => c.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    "slow",
                    "-crf",
                    "16",
                    "-pix_fmt",
                    "yuv420p",
                    "-profile:v",
                    "high",
                    "-movflags",
                    "+faststart",
                ]),
            };
            c.arg(path);
        }
        Ok(Self {
            ffmpeg: c.stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?,
            size: (width, height),
        })
    }

    pub fn push(&mut self, p: &Picture) -> io::Result<()> {
        if (p.width, p.height) != self.size {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame size changed"));
        }
        let bytes: Vec<u8> = p
            .rgb
            .iter()
            .flatten()
            .flat_map(|v| ((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes())
            .collect();
        self.ffmpeg.stdin.as_mut().ok_or(io::ErrorKind::BrokenPipe)?.write_all(&bytes)
    }

    pub fn finish(mut self) -> io::Result<()> {
        drop(self.ffmpeg.stdin.take());
        let out = self.ffmpeg.wait_with_output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(String::from_utf8_lossy(&out.stderr).into_owned()))
        }
    }
}
