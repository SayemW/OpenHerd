//! Bodies: streamed through, or read whole (up to a limit) where the gate reads them, decoded
//! from their `Content-Encoding` so the gate reads what the service will.

use std::io::Read;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt as _, Empty, Full, Limited};
use hyper::body::Incoming;

/// An error inside a body.
pub(crate) type BoxError = Box<dyn std::error::Error + Send + Sync>;
/// A body the gate sends: whole, or streamed.
pub(crate) type Body = BoxBody<Bytes, BoxError>;

/// The most the gate reads of a body it checks or changes (decoded, too): 64 MiB.
pub(crate) const LIMIT: usize = 64 << 20;

/// A whole body.
pub(crate) fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

/// No body.
pub(crate) fn empty() -> Body {
    Empty::new().map_err(|never| match never {}).boxed()
}

/// A body streamed through as it comes.
pub(crate) fn stream(body: Incoming) -> Body {
    body.map_err(BoxError::from).boxed()
}

/// A body read whole; Err if it's past `limit` or breaks off.
pub(crate) async fn read<B>(body: B, limit: usize) -> Result<Bytes, String>
where
    B: hyper::body::Body<Data = Bytes>,
    B::Error: Into<BoxError>,
{
    match Limited::new(body, limit).collect().await {
        Ok(all) => Ok(all.to_bytes()),
        Err(e) if e.is::<http_body_util::LengthLimitError>() => {
            Err(format!("past the {} MiB the gate reads", limit >> 20))
        }
        Err(e) => Err(format!("it broke off: {e}")),
    }
}

/// A body decoded from its `Content-Encoding` (gzip, deflate, br, zstd, one after another as
/// listed); Err for one the gate can't read.
pub(crate) fn decode(raw: &[u8], encoding: Option<&str>) -> Result<Vec<u8>, String> {
    let codings: Vec<String> = encoding
        .unwrap_or("")
        .split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| !c.is_empty() && c != "identity")
        .collect();
    let mut data = raw.to_vec();
    for coding in codings.iter().rev() {
        data = match coding.as_str() {
            "gzip" | "x-gzip" => all(flate2::read::MultiGzDecoder::new(&data[..]))?,
            "deflate" => all(flate2::read::ZlibDecoder::new(&data[..]))
                .or_else(|_| all(flate2::read::DeflateDecoder::new(&data[..])))?,
            "br" => all(brotli_decompressor::Decompressor::new(&data[..], 4096))?,
            "zstd" => all(ruzstd::decoding::StreamingDecoder::new(&data[..])
                .map_err(|e| format!("its zstd can't be read: {e}"))?)?,
            other => {
                return Err(format!(
                    "its Content-Encoding {other} isn't one the gate reads"
                ));
            }
        };
    }
    Ok(data)
}

/// Everything a decoder gives, up to the limit.
fn all(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    reader
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("its encoding can't be read: {e}"))?;
    if out.len() > LIMIT {
        return Err(format!(
            "past the {} MiB the gate reads, decoded",
            LIMIT >> 20
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn encodings_are_read() {
        let text = br#"{"mcp_servers": [1]}"#;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(text).unwrap();
        let gz = gz.finish().unwrap();
        assert_eq!(decode(&gz, Some("gzip")).unwrap(), text);
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(text).unwrap();
        assert_eq!(decode(&z.finish().unwrap(), Some("Deflate")).unwrap(), text);
        let zstd = ruzstd::encoding::compress_to_vec(
            &text[..],
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        assert_eq!(decode(&zstd, Some("zstd")).unwrap(), text);
        assert_eq!(decode(text, None).unwrap(), text);
        assert_eq!(decode(text, Some("identity")).unwrap(), text);
        assert!(decode(text, Some("gzip")).is_err(), "not gzip at all");
        assert!(decode(text, Some("compress")).is_err());
    }
}
