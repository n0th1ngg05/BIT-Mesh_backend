//! Wire format of the request-response protocols: a 4-byte big-endian length, then the bytes.
//! A request is one frame (master 6.1). A response is `[u16 count]` then `count` times `[u32 length][frame]`.
use std::io;

use bitmesh_contracts::{decode_frame, encode_frame, Envelope, MAX_ENVELOPE_BYTES};
use futures::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use libp2p::request_response;
use libp2p::StreamProtocol;

/// Larger than any frame: snappy can expand slightly, and a response may hold several frames.
pub const MAX_WIRE_BYTES: usize = 4 * (MAX_ENVELOPE_BYTES + 1024);

#[derive(Clone, Default)]
pub struct BytesCodec;

async fn read_bytes<T: AsyncRead + Unpin + Send>(io: &mut T) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    io.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_WIRE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too large"));
    }
    let mut buf = vec![0u8; len];
    io.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn write_bytes<T: AsyncWrite + Unpin + Send>(io: &mut T, data: Vec<u8>) -> io::Result<()> {
    io.write_all(&(data.len() as u32).to_be_bytes()).await?;
    io.write_all(&data).await?;
    io.close().await
}

#[async_trait::async_trait]
impl request_response::Codec for BytesCodec {
    type Protocol = StreamProtocol;
    type Request = Vec<u8>;
    type Response = Vec<u8>;

    async fn read_request<T>(&mut self, _: &Self::Protocol, io: &mut T) -> io::Result<Vec<u8>>
    where
        T: AsyncRead + Unpin + Send,
    {
        read_bytes(io).await
    }
    async fn read_response<T>(&mut self, _: &Self::Protocol, io: &mut T) -> io::Result<Vec<u8>>
    where
        T: AsyncRead + Unpin + Send,
    {
        read_bytes(io).await
    }
    async fn write_request<T>(&mut self, _: &Self::Protocol, io: &mut T, req: Vec<u8>) -> io::Result<()>
    where
        T: AsyncWrite + Unpin + Send,
    {
        write_bytes(io, req).await
    }
    async fn write_response<T>(&mut self, _: &Self::Protocol, io: &mut T, resp: Vec<u8>) -> io::Result<()>
    where
        T: AsyncWrite + Unpin + Send,
    {
        write_bytes(io, resp).await
    }
}

pub fn encode_envelopes(envs: &[Envelope]) -> Vec<u8> {
    let mut out = (envs.len() as u16).to_be_bytes().to_vec();
    for env in envs {
        let frame = encode_frame(env);
        out.extend_from_slice(&(frame.len() as u32).to_be_bytes());
        out.extend_from_slice(&frame);
    }
    out
}

pub fn decode_envelopes(bytes: &[u8]) -> Result<Vec<Envelope>, String> {
    let count = u16::from_be_bytes(bytes.get(..2).ok_or("short response")?.try_into().unwrap()) as usize;
    let mut pos = 2;
    let mut out = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let len = u32::from_be_bytes(bytes.get(pos..pos + 4).ok_or("short response")?.try_into().unwrap()) as usize;
        pos += 4;
        let frame = bytes.get(pos..pos + len).ok_or("short response")?;
        pos += len;
        out.push(decode_frame(frame).map_err(|e| e.to_string())?);
    }
    if pos != bytes.len() {
        return Err("trailing bytes in response".into());
    }
    Ok(out)
}
