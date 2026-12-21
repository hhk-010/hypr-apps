//! Just enough of WAV to read a recording for `--transcribe`: PCM of 16, 24
//! or 32 bits, or 32-bit floats, any rate and channel count.

#[derive(Debug)]
pub struct Wav {
    pub rate: u32,
    pub channels: u16,
    /// Interleaved, from -1 to 1.
    pub samples: Vec<f32>,
}

pub fn read(bytes: &[u8]) -> Result<Wav, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".to_owned());
    }
    let mut format = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8).saturating_add(size).min(bytes.len())];
        match id {
            b"fmt " if body.len() >= 16 => {
                let word = |offset: usize| u16::from_le_bytes([body[offset], body[offset + 1]]);
                let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                // 0xFFFE is WAVE_FORMAT_EXTENSIBLE, whose real kind is in its first GUID bytes.
                let kind = if word(0) == 0xFFFE && body.len() >= 26 { word(24) } else { word(0) };
                format = Some((kind, word(2), rate, word(14)));
            }
            b"data" => {
                let (kind, channels, rate, bits) = format.ok_or("the WAV file has no format before its data")?;
                let samples = match (kind, bits) {
                    (1, 16) => {
                        body.as_chunks::<2>().0.iter().map(|&b| f32::from(i16::from_le_bytes(b)) / 32_768.0).collect()
                    }
                    (1, 24) => body
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|&[a, b, c]| (i32::from_le_bytes([0, a, b, c]) >> 8) as f32 / 8_388_608.0)
                        .collect(),
                    (1, 32) => body
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&b| i32::from_le_bytes(b) as f32 / 2_147_483_648.0)
                        .collect(),
                    (3, 32) => body.as_chunks::<4>().0.iter().map(|&b| f32::from_le_bytes(b)).collect(),
                    _ => return Err(format!("WAV format {kind} with {bits}-bit samples is not read")),
                };
                return Ok(Wav { rate, channels, samples });
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        at += 8 + size + (size & 1);
    }
    Err("the WAV file has no data".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(kind: u16, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WAVE".to_vec();
        bytes.extend(b"LIST\x03\0\0\0abc\0");
        bytes.extend(b"fmt \x10\0\0\0");
        bytes.extend(kind.to_le_bytes());
        bytes.extend(channels.to_le_bytes());
        bytes.extend(16_000u32.to_le_bytes());
        bytes.extend([0; 6]);
        bytes.extend(bits.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(data);
        bytes
    }

    #[test]
    fn sixteen_bit_pcm_is_read_past_other_chunks() {
        let read = read(&wav(1, 2, 16, &[0x00, 0x40, 0x00, 0xC0])).unwrap();
        assert_eq!((read.rate, read.channels), (16_000, 2));
        assert_eq!(read.samples, vec![0.5, -0.5]);
    }

    #[test]
    fn floats_and_wider_pcm_are_read() {
        assert_eq!(read(&wav(3, 1, 32, &0.25f32.to_le_bytes())).unwrap().samples, vec![0.25]);
        assert_eq!(read(&wav(1, 1, 24, &[0x00, 0x00, 0xC0])).unwrap().samples, vec![-0.5]);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read(b"ID3 not a wav").is_err());
        assert!(read(&wav(85, 1, 16, &[0, 0])).unwrap_err().contains("85"));
    }
}
