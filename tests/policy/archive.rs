//! A loopback GitHub release, including its archive and signed-off file names.
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
};

pub struct Archive {
    pub url: String,
    addr: std::net::SocketAddr,
    thread: Option<thread::JoinHandle<()>>,
}
impl Archive {
    pub fn new(tag: &str, binary: &[u8], wrong: bool, texts: bool) -> Self {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        let mut put = |path: &str, data: &[u8], mode: u32| {
            let mut h = tar::Header::new_gnu();
            if path.ends_with('/') {
                h.set_entry_type(tar::EntryType::Directory)
            }
            h.set_mode(mode);
            h.set_size(data.len() as u64);
            h.set_cksum();
            tar.append_data(&mut h, path, data).unwrap();
        };
        put("atm", binary, 0o755);
        if texts && (tag == "v1.0.0" || tag == concat!("v", env!("CARGO_PKG_VERSION"))) {
            tar.append_dir_all("share", Path::new(env!("CARGO_MANIFEST_DIR")).join("share"))
                .unwrap();
        } else if texts {
            put("share/", b"", 0o755);
            put("share/atm/", b"", 0o755);
            put(
                "share/atm/SYSTEM.md",
                format!("SYSTEM.md of {tag}\n").as_bytes(),
                0o644,
            );
        }
        let data = tar.into_inner().unwrap().finish().unwrap();
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            std::env::consts::OS
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "amd64",
            a => a,
        };
        let name = format!("atm-{tag}-{os}-{arch}.tar.gz");
        let hash = Sha256::digest(if wrong {
            b"another archive".as_slice()
        } else {
            &data
        });
        let sums = format!("{hash:x}  {name}\n");
        let srv = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = srv.local_addr().unwrap();
        let url = format!("http://{addr}");
        let tag = tag.to_string();
        let release = json!({"tag_name":tag,"assets":[
            {"name":name,"browser_download_url":format!("{url}/download/{name}")},
            {"name":"checksums.txt","browser_download_url":format!("{url}/download/checksums.txt")}
        ]})
        .to_string();
        let worker = thread::spawn(move || {
            for conn in srv.incoming() {
                let mut conn = conn.unwrap();
                let mut input = BufReader::new(&conn);
                let mut first = String::new();
                if input.read_line(&mut first).unwrap() == 0 {
                    break;
                }
                for line in input.lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap();
                let base = "/repos/thellmwhisperer/agentic-team-member/releases/";
                let body = if path == format!("{base}latest") || path == format!("{base}tags/{tag}")
                {
                    release.as_bytes()
                } else if path == format!("/download/{name}") {
                    &data
                } else if path == "/download/checksums.txt" {
                    sums.as_bytes()
                } else {
                    conn.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                        .unwrap();
                    continue;
                };
                write!(
                    conn,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                conn.write_all(body).unwrap();
            }
        });
        Self {
            url,
            addr,
            thread: Some(worker),
        }
    }
}
impl Drop for Archive {
    fn drop(&mut self) {
        let _ = TcpStream::connect(self.addr);
        let _ = self.thread.take().unwrap().join();
    }
}
pub fn fake(tag: &str) -> String {
    if tag.is_empty() {
        return "#!/bin/sh\nexit 1\n".into();
    }
    format!("#!/bin/sh\necho 'atm {tag} (abc1234) 2026-10-13T00:00:00Z'\n")
}
