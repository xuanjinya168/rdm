use crate::bridge::BRIDGE_PORT;

const MUTEX_NAME: &str = "com.rdm.desktop.single-instance";

pub struct InstanceGuard {
    _inner: single_instance::SingleInstance,
}

impl InstanceGuard {
    pub fn acquire() -> Option<Self> {
        match single_instance::SingleInstance::new(MUTEX_NAME) {
            Ok(inner) if inner.is_single() => Some(Self { _inner: inner }),
            Ok(_) => None,
            Err(error) => {
                tracing::warn!("single-instance mutex failed: {error}");
                Some(Self {
                    _inner: single_instance::SingleInstance::new(&format!(
                        "{MUTEX_NAME}-fallback-{}",
                        std::process::id()
                    ))
                    .ok()?,
                })
            }
        }
    }
}

pub fn handoff_to_running_instance(url: Option<&str>) {
    let body = serde_json::json!({ "url": url });
    let payload = body.to_string();
    let request = format!(
        "POST /launch HTTP/1.1\r\nHost: 127.0.0.1:{BRIDGE_PORT}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    if let Err(error) = std::net::TcpStream::connect(("127.0.0.1", BRIDGE_PORT))
        .and_then(|mut stream| {
            use std::io::Write;
            stream.write_all(request.as_bytes())?;
            stream.flush()
        })
    {
        tracing::warn!("Failed to hand off URL to the running instance: {error}");
    }
}
