//! 子プロセスの入出力を待機と並行して受け渡し、待ちに期限を設ける。

use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(20);

pub struct CapturedPipe {
    reader: BufReader<Chunks>,
    received: Received,
}

/// パイプに届いた出力の写し。読み進めた位置とは関係なく、届いた分をすべて持つ。
#[derive(Clone, Default)]
pub struct Received(Arc<Mutex<Vec<u8>>>);

impl Received {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl CapturedPipe {
    pub fn new(mut pipe: impl Read + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        let received = Received::default();
        let copy = received.clone();
        std::thread::spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => return,
                    Ok(read) => {
                        copy.0.lock().unwrap().extend_from_slice(&buffer[..read]);
                        if sender.send(Ok(buffer[..read].to_vec())).is_err() {
                            return;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        return;
                    }
                }
            }
        });
        Self {
            reader: BufReader::new(Chunks {
                receiver,
                current: Cursor::new(Vec::new()),
            }),
            received,
        }
    }

    /// 届いた出力の写し。待たずに、これまでに届いた分を見られる。
    pub fn received(&self) -> Received {
        self.received.clone()
    }
}

impl Read for CapturedPipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buffer)
    }
}

impl BufRead for CapturedPipe {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.reader.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.reader.consume(amount);
    }
}

struct Chunks {
    receiver: Receiver<io::Result<Vec<u8>>>,
    current: Cursor<Vec<u8>>,
}

impl Read for Chunks {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if self.current.position() == self.current.get_ref().len() as u64 {
            self.current = match self.receiver.recv_timeout(TIMEOUT) {
                Ok(bytes) => Cursor::new(bytes?),
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "process output did not arrive",
                    ));
                }
            };
        }
        self.current.read(buffer)
    }
}

/// 子の stdin への書き込み。別のスレッドで書き、書き終えたら閉じる。
pub struct Feeding {
    written: Receiver<io::Result<()>>,
}

/// `input` を別のスレッドで `stdin` に書く。パイプの容量を超える入力でも、子の出力の回収や
/// 終了の待ちと並行して進む。
pub fn feed(mut stdin: impl Write + Send + 'static, input: Vec<u8>) -> Feeding {
    let (sender, written) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(stdin.write_all(&input));
    });
    Feeding { written }
}

impl Feeding {
    /// 書き終わるのを待つ。子が読まずに先に終わったら BrokenPipe の誤り。分かるのは、入力が
    /// パイプに収まらないか、書き込みより先に子が終わったときだけ。
    pub fn finish(self) -> io::Result<()> {
        self.written.recv_timeout(TIMEOUT).unwrap_or_else(|_| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "process input was not written",
            ))
        })
    }

    /// 書き終わるのを待つ。子が読まずに先に終わったときの BrokenPipe は、子の振る舞いとして
    /// 受け入れる（stdin を読まずに断るコマンドもある）。
    pub fn finish_even_if_unread(self) -> io::Result<()> {
        match self.finish() {
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            written => written,
        }
    }
}

pub fn wait(child: &mut Child, timeout: Duration) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "process did not exit",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
