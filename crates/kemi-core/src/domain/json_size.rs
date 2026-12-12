use serde::Serialize;

/// 正準 JSON（空白なし）にしたときのバイト数。長さはオブジェクトのキーの順に依らないので、
/// `serde_json::Value` を経由せず、書いたバイト数を数えるだけにする。
pub fn canonical_size<T: Serialize + ?Sized>(value: &T) -> usize {
    let mut counter = ByteCounter(0);
    serde_json::to_writer(&mut counter, value).expect("the value serializes to JSON");
    counter.0
}

/// 書かれたバイト数だけを数える書き先。
struct ByteCounter(usize);

impl std::io::Write for ByteCounter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
