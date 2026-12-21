//! Downloads that the reader asked for. Nothing here starts by itself.
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Larger than any file Betelgeuse needs, so a wrong answer cannot fill the disk.
pub const MAX_FILE: u64 = 1_000_000_000;
const STOPPED: &str = "The download was stopped. Press Download to continue it later.";

/// Shared between the window and the thread that downloads.
#[derive(Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    pub fn percent(&self) -> u64 {
        match self.total.load(Relaxed) {
            0 => 0,
            total => (self.done.load(Relaxed) * 100 / total).min(100),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }
}

fn save_error(err: std::io::Error) -> String {
    format!("Could not save the download: {err}")
}

/// Downloads to `part` and checks the file. The part stays after a lost connection
/// or a stop, so the next try continues it.
pub fn fetch(url: &str, sha: &str, part: &Path, progress: &Progress) -> Result<(), String> {
    download(url, part, progress)?;
    if checksum(part).map_err(save_error)? != sha {
        let _ = fs::remove_file(part);
        return Err(
            "The downloaded file was damaged or changed, so please download it again.".into(),
        );
    }
    Ok(())
}

pub fn checksum(file: &Path) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(file)?, &mut hash)?;
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn download(url: &str, part: &Path, progress: &Progress) -> Result<(), String> {
    let agent = crate::ai_server::agent(20, 60);
    let mut lost = 0;
    loop {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(part)
            .map_err(save_error)?;
        // Not opened for appending: Windows then refuses to empty the file below.
        let start = file.seek(SeekFrom::End(0)).map_err(save_error)?;
        progress.done.store(start, Relaxed);
        let answer = agent
            .get(url)
            .set("Range", &format!("bytes={start}-"))
            .call();
        let error = match answer {
            // 416: the part already holds the whole file.
            Err(ureq::Error::Status(416, _)) if start > 0 => return Ok(()),
            Err(err) => err.to_string(),
            Ok(answer) => {
                if answer.status() != 206 {
                    // This server sends everything again from the beginning.
                    file.set_len(0).map_err(save_error)?;
                    file.rewind().map_err(save_error)?;
                    progress.done.store(0, Relaxed);
                }
                let expected = answer
                    .header("Content-Length")
                    .and_then(|size| size.parse::<u64>().ok());
                let already = progress.done.load(Relaxed);
                progress
                    .total
                    .store(expected.map_or(0, |size| already + size), Relaxed);
                match receive(answer.into_reader(), &mut file, progress)? {
                    (size, None) if expected.is_none_or(|all| size >= all) => return Ok(()),
                    (size, error) => {
                        if size > 0 {
                            lost = 0;
                        }
                        error.unwrap_or_else(|| "the connection was closed".into())
                    }
                }
            }
        };
        lost += 1;
        if progress.cancelled.load(Relaxed) {
            return Err(STOPPED.into());
        }
        if lost > 3 {
            return Err(format!(
                "The download stopped: {error}. What has arrived is kept, so press Download to continue."
            ));
        }
        std::thread::sleep(std::time::Duration::from_secs(if cfg!(test) {
            0
        } else {
            3
        }));
    }
}

/// Returns how much arrived and, for a broken connection, why it ended.
fn receive(
    mut input: impl Read,
    file: &mut fs::File,
    progress: &Progress,
) -> Result<(u64, Option<String>), String> {
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        if progress.cancelled.load(Relaxed) {
            return Err(STOPPED.into());
        }
        match input.read(&mut buffer) {
            Ok(0) => return Ok((size, None)),
            Ok(count) => {
                file.write_all(&buffer[..count]).map_err(save_error)?;
                size += count as u64;
                if progress.done.fetch_add(count as u64, Relaxed) > MAX_FILE {
                    return Err("The file is larger than expected.".into());
                }
            }
            Err(err) => return Ok((size, Some(err.to_string()))),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// Closes the first connection after `cut` bytes, then answers the asked range.
    pub fn weak_server(body: Vec<u8>, cut: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for round in 0.. {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut start = 0;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_ascii_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        start = range.trim_end_matches('-').parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let rest = &body[start..];
                let send = if round == 0 { &rest[..cut] } else { rest };
                let _ = write!(
                    stream,
                    "HTTP/1.1 206 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    rest.len()
                );
                let _ = stream.write_all(send);
            }
        });
        url
    }

    #[test]
    fn a_server_that_ignores_the_range_starts_the_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let (part, whole) = (dir.path().join("part"), dir.path().join("whole"));
        fs::write(&whole, "the whole file").unwrap();
        fs::write(&part, "an old and longer beginning").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            for _ in lines.map_while(|line| line.ok().filter(|line| !line.is_empty())) {}
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nthe whole file")
                .unwrap();
        });
        fetch(
            &url,
            &checksum(&whole).unwrap(),
            &part,
            &Progress::default(),
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(&part).unwrap(), b"the whole file");
    }

    #[test]
    fn stopped_and_damaged_downloads_are_not_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("part");
        let url = weak_server(vec![1; 100], 10);
        let stopped = Progress::default();
        stopped.cancel();
        assert_eq!(fetch(&url, "x", &part, &stopped).unwrap_err(), STOPPED);
        let progress = Progress::default();
        assert!(fetch(&url, "x", &part, &progress)
            .unwrap_err()
            .contains("damaged"));
        assert_eq!(progress.percent(), 100);
        assert!(!part.exists());
    }
}
