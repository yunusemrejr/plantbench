//! Shared behaviour of the plantbench tools: guided input, opening the HTML report
//! in a browser, keeping a double-clicked Windows window open, the about text,
//! and a streaming SHA-256 fingerprint.
//!
//! Nothing here uses a crate outside the standard library, so every tool gets
//! the same behaviour without another dependency.
//!
//! Typical use from a tool's `main`:
//!
//! ```no_run
//! use plantbench::launch;
//!
//! # fn run() -> std::io::Result<()> {
//! let file = match std::env::args_os().nth(1) {
//!     Some(arg) => std::path::PathBuf::from(arg),
//!     None => {
//!         print!("{}", launch::about("plantbench-demo", "0.1.0", "Reads a demo export."));
//!         match launch::guided_path()? {
//!             Some(path) => path,
//!             None => {
//!                 launch::pause_before_exit();
//!                 return Ok(());
//!             }
//!         }
//!     }
//! };
//! # let _ = file;
//! # Ok(())
//! # }
//! ```

use std::fs::File;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Credit line of the plantbench tools.
///
/// Kept here as well as in the crate root so a tool's `--version`/about text
/// and its reports can never disagree.
pub use crate::CREDIT;

/// Builds the short header shown in guided mode and by `--version`.
///
/// The text is `tool version`, then the one-line summary when it is not empty,
/// a blank line, and the licence with the credit line.
pub fn about(tool: &str, version: &str, summary: &str) -> String {
    let mut text = format!("{tool} {version}\n");
    let summary = summary.trim();
    if !summary.is_empty() {
        text.push_str(summary);
        text.push('\n');
    }
    text.push_str("\nLicence MIT. ");
    text.push_str(CREDIT);
    text.push('\n');
    text
}

/// How input was supplied. `Guided(None)` means the user cancelled.
#[derive(Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Path(PathBuf),
    Demo,
    Guided(Option<PathBuf>),
    Error(String),
}

/// Resolve arguments (including `argv[0]`) or ask for a file or `demo`.
pub fn resolve_input<I, S>(args: I, intro: &str) -> LaunchMode
where
    I: IntoIterator<Item = S>,
    S: Into<std::ffi::OsString>,
{
    let mut args = args.into_iter();
    let _ = args.next();
    if let Some(arg) = args.next() {
        let arg = arg.into();
        if arg == "demo" {
            return LaunchMode::Demo;
        }
        return LaunchMode::Path(PathBuf::from(arg));
    }
    println!("{intro}\nDrag a file onto this window and press Enter, or type demo.");
    let mut line = Vec::new();
    match io::stdin().lock().read_until(b'\n', &mut line) {
        Ok(_) => {
            let cleaned = clean_path_bytes(&line);
            if cleaned.eq_ignore_ascii_case(b"demo") {
                LaunchMode::Demo
            } else if cleaned.is_empty() {
                LaunchMode::Guided(None)
            } else {
                LaunchMode::Guided(Some(path_from_bytes(cleaned)))
            }
        }
        Err(error) => LaunchMode::Error(error.to_string()),
    }
}

/// Reads a file path from the user, for sessions started without arguments.
///
/// Prints a one-time hint, then reads one line at a time. The path may be
/// quoted (as some consoles produce when a file is dragged in). The same line
/// is asked again after a path that does not exist or names a folder. An empty
/// line, end of input or Ctrl+C ends guided mode; `None` means the caller
/// should exit quietly.
pub fn guided_path() -> io::Result<Option<PathBuf>> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    prompt_path(&mut input, &mut output)
}

/// The testable core of [`guided_path`].
fn prompt_path<R: BufRead, W: Write>(input: &mut R, output: &mut W) -> io::Result<Option<PathBuf>> {
    writeln!(
        output,
        "Drag a file onto this window and press Enter, or type its path."
    )?;
    writeln!(output, "Press Enter with nothing to quit.")?;
    loop {
        write!(output, "Path: ")?;
        output.flush()?;

        let mut line = Vec::new();
        if input.read_until(b'\n', &mut line)? == 0 {
            writeln!(output)?;
            return Ok(None);
        }
        let entered = clean_path_bytes(&line);
        if entered.is_empty() {
            return Ok(None);
        }
        let path = path_from_bytes(entered);

        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => return Ok(Some(path)),
            Ok(_) => {
                writeln!(output, "That is a folder, not a file: {}", path.display())?;
                writeln!(
                    output,
                    "Drag the file itself onto this window, or type its full path."
                )?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                writeln!(output, "No such file: {}", path.display())?;
                writeln!(
                    output,
                    "Check the path and try again, or press Enter with nothing to quit."
                )?;
            }
            Err(error) => {
                writeln!(output, "Cannot read {}: {}", path.display(), error)?;
            }
        }
    }
}

/// Trims the line ending and console padding, then removes one pair of
/// matching surrounding quotes. Bytes inside the quotes are kept as typed,
/// because a file name may legitimately end in a space.
fn clean_path_bytes(line: &[u8]) -> &[u8] {
    let trimmed = line.trim_ascii();
    if trimmed.len() >= 2 {
        let first = trimmed[0];
        if (first == b'"' || first == b'\'') && trimmed[trimmed.len() - 1] == first {
            return &trimmed[1..trimmed.len() - 1];
        }
    }
    trimmed
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    // A Windows console delivers UTF-8 here; lossy conversion only affects a
    // path that could not exist under that spelling anyway.
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Whether a report should be opened automatically.
///
/// False when the caller passed `--no-open`, and false when stdout is not a
/// terminal (a pipeline or a service), so batch runs never launch a browser.
pub fn should_open_browser(no_open: bool) -> bool {
    !no_open && io::stdout().is_terminal()
}

/// Opens `target` with the desktop's default application for its type.
///
/// The tool's self-contained HTML report is the intended target. The browser
/// process is started and not waited for: some launchers block until the
/// browser exits. A failure (for example `xdg-open` missing on a bare server)
/// is returned so the caller can print the report path and keep the result.
pub fn open_in_browser(target: &Path) -> io::Result<()> {
    // Shell launchers treat relative names starting with "-" as switches.
    let target = std::path::absolute(target)?;
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command.arg(target);
        command
    };

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(target);
        command
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        // A minimal Linux desktop can have GIO but no xdg-utils.
        match Command::new("xdg-open").arg(&target).spawn() {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let mut command = Command::new("gio");
        command.arg("open").arg(target);
        command
    };

    #[cfg(not(any(unix, windows)))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(target);
        command
    };

    command.spawn()?;
    Ok(())
}

/// Keeps a double-clicked Windows console window open until Enter is pressed.
///
/// Does nothing on other platforms, and nothing on Windows when stdin is not a
/// terminal (the run was redirected or started by a service). Call it once at
/// the end of a guided run, after the summary and any error message.
pub fn pause_before_exit() {
    pause_if_own_console();
}

/// Pause only when this process owns its Windows console.
pub fn pause_if_own_console() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
        }
        let mut processes = [0_u32; 2];
        // The array is valid for the count supplied to the Windows API.
        if unsafe { GetConsoleProcessList(processes.as_mut_ptr(), 2) } != 1 {
            return;
        }
        let stdin = io::stdin();
        if !stdin.is_terminal() {
            return;
        }
        let stdout = io::stdout();
        let mut output = stdout.lock();
        let _ = writeln!(output, "\nPress Enter to close this window.");
        let _ = output.flush();
        let mut line = String::new();
        let _ = stdin.lock().read_line(&mut line);
    }
}

/// Streaming SHA-256 (FIPS 180-4).
///
/// Feed bytes with [`Sha256::update`] and call [`Sha256::finish`] once. The
/// state keeps only one 64-byte block, so a multi-gigabyte export hashes in
/// constant memory. Use [`sha256_file_hex`] for the common report fingerprint.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length: u64,
}

impl Sha256 {
    /// Starts a new, empty hash.
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0; 64],
            buffered: 0,
            length: 0,
        }
    }

    /// Adds bytes to the hash. May be called any number of times.
    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);

        if self.buffered > 0 {
            let take = (64 - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }

        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }

        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    /// Finishes the hash and returns the 32 digest bytes.
    pub fn finish(mut self) -> [u8; 32] {
        let bit_length = self.length.wrapping_mul(8);
        let padding_length = if self.buffered < 56 {
            56 - self.buffered
        } else {
            120 - self.buffered
        };
        let mut padding = [0u8; 64];
        padding[0] = 0x80;
        self.update(&padding[..padding_length]);
        self.update(&bit_length.to_be_bytes());
        debug_assert_eq!(self.buffered, 0);

        let mut digest = [0u8; 32];
        for (index, word) in self.state.iter().enumerate() {
            digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        digest
    }

    /// Finishes the hash and returns it as 64 lowercase hexadecimal characters.
    pub fn finish_hex(self) -> String {
        hex_digest(&self.finish())
    }

    /// Hashes a complete in-memory byte slice.
    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut hasher = Self::new();
        hasher.update(data);
        hasher.finish()
    }

    fn compress(&mut self, block: &[u8]) {
        debug_assert_eq!(block.len(), 64);
        let mut schedule = [0u32; 64];
        for (index, chunk) in block.chunks_exact(4).enumerate() {
            schedule[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for index in 16..64 {
            let x = schedule[index - 15];
            let y = schedule[index - 2];
            let small0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let small1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(small0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(small1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for index in 0..64 {
            let big1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(big1)
                .wrapping_add(choose)
                .wrapping_add(K[index])
                .wrapping_add(schedule[index]);
            let big0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = big0.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

/// Hashes everything a reader produces, retrying interrupted reads.
///
/// The reader is consumed and never closed explicitly; dropping it closes a
/// file. Errors from the reader, including a disk error halfway through, are
/// returned so the caller never reports a fingerprint of a partial file.
pub fn sha256_reader<R: Read>(mut reader: R) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(hasher.finish()),
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Hashes a file in fixed-size reads.
pub fn sha256_file(path: &Path) -> io::Result<[u8; 32]> {
    sha256_reader(File::open(path)?)
}

/// Hashes a file and returns 64 lowercase hexadecimal characters.
/// SHA-256 fingerprint of a file, encoded as lowercase hexadecimal.
pub fn sha256_hex(path: impl AsRef<Path>) -> io::Result<String> {
    sha256_file_hex(path.as_ref())
}

pub fn sha256_file_hex(path: &Path) -> io::Result<String> {
    Ok(hex_digest(&sha256_file(path)?))
}

fn hex_digest(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

/// SHA-256 round constants, FIPS 180-4 section 4.2.2.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::process;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let number = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "plantbench-launch-{}-{}-{}",
                tag,
                process::id(),
                number
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn hash(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hasher.finish_hex()
    }

    fn run_prompt(input: &[u8]) -> (Option<PathBuf>, String) {
        let mut input = input;
        let mut output = Vec::new();
        let result = prompt_path(&mut input, &mut output).expect("prompt I/O");
        (
            result,
            String::from_utf8(output).expect("prompt output is UTF-8"),
        )
    }

    #[test]
    fn sha256_matches_fips_vectors() {
        // Empty message.
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // "abc".
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56 bytes: the padding boundary.
        assert_eq!(
            hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // One million 'a' characters, fed in uneven chunks.
        let million = vec![b'a'; 1_000_000];
        let mut hasher = Sha256::new();
        for chunk in million.chunks(999) {
            hasher.update(chunk);
        }
        assert_eq!(
            hasher.finish_hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn sha256_streaming_matches_one_shot() {
        let data = b"The quick brown fox jumps over the lazy dog, repeatedly and unevenly.";
        let expected = hash(data);
        for chunk_size in [1, 2, 3, 7, 63, 64, 65, 127] {
            let mut hasher = Sha256::new();
            for chunk in data.chunks(chunk_size) {
                hasher.update(chunk);
            }
            assert_eq!(hasher.finish_hex(), expected, "chunk size {chunk_size}");
        }
        assert_eq!(hash(&[]), Sha256::new().finish_hex());
        assert_eq!(Sha256::digest(data), {
            let mut hasher = Sha256::new();
            hasher.update(data);
            hasher.finish()
        });
    }

    #[test]
    fn sha256_file_hashes_on_disk_content() {
        let dir = TempDir::new("sha-file");
        let file = dir.path().join("abc.csv");
        fs::write(&file, b"abc").expect("write sample");

        assert_eq!(
            sha256_file_hex(&file).expect("hash file"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_file(&file).expect("hash bytes"),
            Sha256::digest(b"abc")
        );
    }

    #[test]
    fn sha256_reader_retries_interruptions_and_short_reads() {
        struct Flaky<'a> {
            data: &'a [u8],
            position: usize,
            calls: usize,
        }

        impl Read for Flaky<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                self.calls += 1;
                if self.calls % 2 == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "simulated signal",
                    ));
                }
                let remaining = self.data.len() - self.position;
                let take = remaining.min(buffer.len()).min(5);
                buffer[..take].copy_from_slice(&self.data[self.position..self.position + take]);
                self.position += take;
                Ok(take)
            }
        }

        let data = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        let digest = sha256_reader(Flaky {
            data,
            position: 0,
            calls: 0,
        })
        .expect("hash reader");
        assert_eq!(
            hex_digest(&digest),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sha256_file_reports_missing_file() {
        let dir = TempDir::new("sha-missing");
        let error = sha256_file(&dir.path().join("absent.csv")).expect_err("must fail");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn prompt_accepts_an_existing_file() {
        let dir = TempDir::new("prompt-ok");
        let file = dir.path().join("sample.csv");
        fs::write(&file, b"a,b\n1,2\n").expect("write sample");

        let input = format!("{}\n", file.display());
        let (result, output) = run_prompt(input.as_bytes());
        assert_eq!(result, Some(file));
        assert!(output.contains("Drag a file onto this window"));
        assert!(output.contains("Path: "));
    }

    #[test]
    fn prompt_accepts_quotes_and_spaces_and_crlf() {
        let dir = TempDir::new("prompt-quoted");
        let file = dir.path().join("with space.csv");
        fs::write(&file, b"x").expect("write sample");

        let input = format!("\"{}\"\r\n", file.display());
        let (result, _) = run_prompt(input.as_bytes());
        assert_eq!(result, Some(file));
    }

    #[test]
    fn prompt_retries_after_missing_path_and_folder() {
        let dir = TempDir::new("prompt-retry");
        let file = dir.path().join("real.csv");
        fs::write(&file, b"x").expect("write sample");

        let input = format!(
            "no-such-file.csv\n{}\n{}\n",
            dir.path().display(),
            file.display()
        );
        let (result, output) = run_prompt(input.as_bytes());
        assert_eq!(result, Some(file));
        assert!(output.contains("No such file: no-such-file.csv"));
        assert!(output.contains("That is a folder, not a file:"));
    }

    #[test]
    fn prompt_ends_on_empty_line_or_end_of_input() {
        let (result, _) = run_prompt(b"\n");
        assert_eq!(result, None);
        let (result, _) = run_prompt(b"   \r\n");
        assert_eq!(result, None);
        let (result, _) = run_prompt(b"");
        assert_eq!(result, None);
    }

    #[test]
    fn prompt_accepts_a_final_line_without_newline() {
        let dir = TempDir::new("prompt-no-newline");
        let file = dir.path().join("sample.csv");
        fs::write(&file, b"x").expect("write sample");

        let input = format!("{}", file.display());
        let (result, _) = run_prompt(input.as_bytes());
        assert_eq!(result, Some(file));
    }

    // macOS file systems refuse names that are not valid UTF-8, so the sample
    // file can only be made on Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn prompt_preserves_non_utf8_file_names() {
        use std::ffi::OsString;
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let dir = TempDir::new("prompt-nonutf8");
        let name = OsString::from_vec(b"sample-\xff.csv".to_vec());
        let file = dir.path().join(&name);
        fs::write(&file, b"x").expect("write sample");

        let mut input = dir.path().as_os_str().as_bytes().to_vec();
        input.push(b'/');
        input.extend_from_slice(b"sample-\xff.csv");
        input.push(b'\n');

        let (result, _) = run_prompt(&input);
        assert_eq!(result, Some(file));
    }

    #[test]
    fn about_contains_tool_version_summary_and_credit() {
        let text = about("plantbench-example", "1.2.3", "Reads an export.");
        assert!(text.starts_with("plantbench-example 1.2.3\n"));
        assert!(text.contains("Reads an export."));
        assert!(text.contains("Licence MIT."));
        assert!(text.contains(CREDIT));

        let without_summary = about("plantbench-example", "1.2.3", "   ");
        assert!(!without_summary.contains("   \n"));
        assert!(without_summary.contains(CREDIT));
    }

    #[test]
    fn no_open_always_suppresses_the_browser() {
        assert!(!should_open_browser(true));
    }

    #[cfg(not(windows))]
    #[test]
    fn pause_is_a_no_op_off_windows() {
        pause_before_exit();
    }
}
