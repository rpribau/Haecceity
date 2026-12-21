//! JSON-RPC over stdio with LSP `Content-Length` framing, and the answers the client gives to
//! server→client requests.

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest message body accepted from a server; a bigger `Content-Length` is a protocol error.
const MAX_BODY: usize = 64 << 20;

/// Read one framed message. `Ok(None)` on a clean end of stream before a header.
pub async fn read_message<R: AsyncBufRead + Unpin>(r: &mut R) -> std::io::Result<Option<Value>> {
    let mut length = None;
    let mut line = String::new();
    let mut first = true;
    loop {
        line.clear();
        if r.read_line(&mut line).await? == 0 {
            return if first {
                Ok(None)
            } else {
                Err(invalid("end of stream inside a header"))
            };
        }
        first = false;
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| invalid(&format!("bad header line {line:?}")))?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            let n: usize = value
                .trim()
                .parse()
                .map_err(|_| invalid(&format!("bad Content-Length {value:?}")))?;
            if n > MAX_BODY {
                return Err(invalid(&format!("Content-Length {n} over {MAX_BODY}")));
            }
            length = Some(n);
        }
    }
    let length = length.ok_or_else(|| invalid("missing Content-Length"))?;
    let mut body = vec![0; length];
    r.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| invalid(&e.to_string()))
}

/// Write one framed message and flush.
pub async fn write_message<W: AsyncWrite + Unpin>(w: &mut W, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    w.write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
        .await?;
    w.write_all(&body).await?;
    w.flush().await
}

pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// Answer to a server→client request so the server does not stall: `workspace/configuration`
/// gets one `null` per requested item, anything else a `null` result.
pub fn answer(id: &Value, method: &str, params: &Value) -> Value {
    let result = if method == "workspace/configuration" {
        let n = params["items"].as_array().map_or(0, Vec::len);
        Value::Array(vec![Value::Null; n])
    } else {
        Value::Null
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    fn frame(body: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{body}", body.len())
    }

    #[tokio::test]
    async fn merged_messages_are_read_one_by_one() {
        let bytes = format!(
            "{}{}",
            frame(r#"{"id":1}"#),
            frame(r#"{"method":"x","params":"é"}"#)
        );
        let mut r = BufReader::new(bytes.as_bytes());
        assert_eq!(read_message(&mut r).await.unwrap(), Some(json!({"id": 1})));
        assert_eq!(
            read_message(&mut r).await.unwrap(),
            Some(json!({"method": "x", "params": "é"}))
        );
        assert_eq!(read_message(&mut r).await.unwrap(), None);
    }

    #[tokio::test]
    async fn split_reads_reassemble_a_message() {
        let (mut tx, rx) = tokio::io::duplex(4);
        let bytes = format!(
            "Content-Type: application/vscode-jsonrpc; charset=utf-8\r\n{}",
            frame(r#"{"jsonrpc":"2.0","id":7,"result":[1,2,3]}"#)
        );
        let writer = tokio::spawn(async move {
            for b in bytes.as_bytes() {
                tx.write_all(&[*b]).await.unwrap();
            }
        });
        let mut r = BufReader::new(rx);
        let msg = read_message(&mut r).await.unwrap().unwrap();
        assert_eq!(msg["id"], 7);
        assert_eq!(msg["result"], json!([1, 2, 3]));
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn bad_headers_are_errors() {
        for bytes in [
            "Content-Length: x\r\n\r\n{}",
            "no colon here\r\n\r\n{}",
            "Content-Type: a\r\n\r\n{}",
            "Content-Length: 99999999999\r\n\r\n",
            "Content-Length: 2\r\n",
            "Content-Length: 3\r\n\r\n{}x",
        ] {
            let mut r = BufReader::new(bytes.as_bytes());
            assert!(read_message(&mut r).await.is_err(), "{bytes:?}");
        }
    }

    #[tokio::test]
    async fn write_then_read_round_trips() {
        let mut buf = Vec::new();
        let msg = request(3, "initialize", json!({"a": "ü"}));
        write_message(&mut buf, &msg).await.unwrap();
        let mut r = BufReader::new(&buf[..]);
        assert_eq!(read_message(&mut r).await.unwrap(), Some(msg));
    }

    #[test]
    fn server_requests_are_answered() {
        let params = json!({"items": [{"section": "a"}, {"section": "b"}]});
        let a = answer(&json!(4), "workspace/configuration", &params);
        assert_eq!(
            a,
            json!({"jsonrpc": "2.0", "id": 4, "result": [null, null]})
        );
        let a = answer(&json!("x"), "client/registerCapability", &json!({}));
        assert_eq!(a, json!({"jsonrpc": "2.0", "id": "x", "result": null}));
    }
}
