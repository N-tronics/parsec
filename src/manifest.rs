use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::net::SocketAddrV4;
use std::str::FromStr;

const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FILENAME_LEN: usize = 32;

#[derive(Debug, Clone)]
pub struct Peer {
    pub ip: String,
    pub port: u16,
}

#[derive(Debug, Clone)]
pub enum ManifestError {
    Io(String),
    TooLarge,
    NotAscii,
    MissingLine(&'static str),
    FieldCount {
        line: usize,
        field: &'static str,
        expected: usize,
        found: usize,
    },
    BadNumber {
        line: usize,
        field: &'static str,
    },
    OutOfRange {
        line: usize,
        field: &'static str,
    },
    UnsupportedVersion(u8),
    BadFilename {
        line: usize,
    },
    BadPeer {
        line: usize,
        entry: usize,
    },
    BadChunkSizes {
        line: usize,
    },
    SizeMismatch,
    UnsupportedHashingAlgorithm,
    BadHash {
        line: usize,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Io(msg) => write!(f, "cannot read manifest: {msg}"),
            ManifestError::TooLarge => write!(f, "manifest exceeds {MAX_MANIFEST_BYTES} bytes"),
            ManifestError::NotAscii => write!(f, "manifest contains non-ASCII bytes"),
            ManifestError::MissingLine(what) => write!(f, "missing line: {what}"),
            ManifestError::FieldCount {
                line,
                field,
                expected,
                found,
            } => write!(
                f,
                "line {line} ({field}): expected {expected} fields, found {found}"
            ),
            ManifestError::BadNumber { line, field } => {
                write!(f, "line {line}: {field} is not a valid decimal number")
            }
            ManifestError::OutOfRange { line, field } => {
                write!(f, "line {line}: {field} is out of range")
            }
            ManifestError::UnsupportedVersion(v) => write!(f, "unsupported manifest version {v}"),
            ManifestError::BadFilename { line } => write!(f, "line {line}: invalid file name"),
            ManifestError::BadPeer { line, entry } => {
                write!(f, "line {line}: peer entry {entry} is not a valid ip:port")
            }
            ManifestError::BadChunkSizes { line } => write!(
                f,
                "line {line}: last chunk size must be between 1 and the chunk size"
            ),
            ManifestError::SizeMismatch => write!(
                f,
                "file size does not equal (chunks - 1) * chunk size + last chunk size"
            ),
            ManifestError::UnsupportedHashingAlgorithm => {
                write!(f, "unsupported hashing algorithm used")
            }
            ManifestError::BadHash { line } => write!(
                f,
                "line {line}: file hash must be printable ASCII without whitespace"
            ),
        }
    }
}

impl std::error::Error for ManifestError {}

#[derive(Debug, Clone)]
pub enum HashAlgorithm {
    SHA256,
    BLAKE3,
}

#[derive(Debug, Clone)]
pub struct Manifest {
    pub version: u8,
    pub filename: String,
    pub filesize: u32,
    pub peers: Vec<Peer>,
    pub n_chunks: u16,
    pub chunk_size: u16,
    pub last_chunk_size: u16,

    pub hash_alg: HashAlgorithm,
    pub file_hash: String,
    pub chunk_hashes: Vec<String>,
}

fn io_err(e: io::Error) -> ManifestError {
    ManifestError::Io(e.to_string())
}

fn read_limited(path: &str) -> Result<String, ManifestError> {
    let file = File::open(path).map_err(io_err)?;
    let mut buf = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(io_err)?;
    if buf.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(ManifestError::TooLarge);
    }
    if !buf.is_ascii() {
        return Err(ManifestError::NotAscii);
    }
    String::from_utf8(buf).map_err(|_| ManifestError::NotAscii)
}

struct ContentLines<'a> {
    inner: std::iter::Enumerate<std::str::Lines<'a>>,
}

impl<'a> ContentLines<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            inner: text.lines().enumerate(),
        }
    }

    fn next_line(&mut self, what: &'static str) -> Result<(usize, &'a str), ManifestError> {
        while let Some((idx, line)) = self.inner.next() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            return Ok((idx + 1, line));
        }
        Err(ManifestError::MissingLine(what))
    }
}

fn parse_uint<T: FromStr>(
    text: &str,
    line: usize,
    field: &'static str,
) -> Result<T, ManifestError> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ManifestError::BadNumber { line, field });
    }
    text.parse::<T>()
        .map_err(|_| ManifestError::OutOfRange { line, field })
}

fn split_fields<'a>(
    line: &'a str,
    line_no: usize,
    field: &'static str,
    expected: usize,
) -> Result<Vec<&'a str>, ManifestError> {
    let fields: Vec<&str> = line.split(';').collect();
    if fields.len() != expected {
        return Err(ManifestError::FieldCount {
            line: line_no,
            field,
            expected,
            found: fields.len(),
        });
    }
    Ok(fields)
}

fn check_filename(name: &str, expected_len: usize, line: usize) -> Result<(), ManifestError> {
    let name_len = name.len();
    let len_ok = name_len == expected_len && 1 <= name_len && name_len <= MAX_FILENAME_LEN;
    let chars_ok = name
        .bytes()
        .all(|b| 0x20 <= b && b <= 0x7E && b != b'/' && b != b'\\');
    if len_ok && chars_ok && name != "." && name != ".." && !name.starts_with('#') {
        Ok(())
    } else {
        Err(ManifestError::BadFilename { line })
    }
}

fn parse_peeer(entry: &str, line: usize, index: usize) -> Result<Peer, ManifestError> {
    let bad = ManifestError::BadPeer { line, entry: index };
    let addr = SocketAddrV4::from_str(entry).map_err(|_| bad.clone())?;
    if addr.port() == 0 {
        return Err(bad);
    }
    Ok(Peer {
        ip: addr.ip().to_string(),
        port: addr.port(),
    })
}

// Parses everything after the version line of a v1 manifest.
fn parse_manifest_v1(lines: &mut ContentLines<'_>) -> Result<Manifest, ManifestError> {
    let (ln, line) = lines.next_line("file name")?;
    let fields = split_fields(line, ln, "filename", 2)?;
    let filename_len: u8 = parse_uint(fields[0], ln, "filename length")?;
    let filename = fields[1];
    check_filename(filename, filename_len as usize, ln)?;

    let (ln, line) = lines.next_line("file size")?;
    let filesize: u32 = parse_uint(line, ln, "file size")?;

    let (ln, line) = lines.next_line("peers")?;
    let fields: Vec<&str> = line.split(';').collect();
    let peer_count: u8 = parse_uint(fields[0], ln, "number of peers")?;
    if peer_count == 0 {
        return Err(ManifestError::OutOfRange {
            line: ln,
            field: "number of peers",
        });
    }
    if fields.len() != 1 + peer_count as usize {
        return Err(ManifestError::FieldCount {
            line: ln,
            field: "number of peers",
            expected: 1 + peer_count as usize,
            found: fields.len(),
        });
    }
    let peers = fields[1..]
        .iter()
        .enumerate()
        .map(|(i, entry)| parse_peeer(entry, ln, i + 1))
        .collect::<Result<Vec<Peer>, ManifestError>>()?;

    let (ln, line) = lines.next_line("chunk sizes")?;
    let fields = split_fields(line, ln, "chunk sizes", 3)?;
    let n_chunks: u16 = parse_uint(fields[0], ln, "number of chunks")?;
    let chunk_size: u16 = parse_uint(fields[1], ln, "chunk size")?;
    let last_chunk_size: u16 = parse_uint(fields[2], ln, "last chunk size")?;
    if n_chunks == 0 {
        return Err(ManifestError::OutOfRange {
            line: ln,
            field: "number of chunks",
        });
    }
    if chunk_size == 0 {
        return Err(ManifestError::OutOfRange {
            line: ln,
            field: "chunk size",
        });
    }
    if last_chunk_size == 0 || last_chunk_size > chunk_size {
        return Err(ManifestError::BadChunkSizes { line: ln });
    }

    let expected_size = (n_chunks as u64 - 1) * chunk_size as u64 + last_chunk_size as u64;
    if expected_size != filesize as u64 {
        return Err(ManifestError::SizeMismatch);
    }

    let (_, line) = lines.next_line("hashing algorithm")?;
    let hash_alg = match line {
        "sha256" => HashAlgorithm::SHA256,
        "blake3" => HashAlgorithm::BLAKE3,
        _ => return Err(ManifestError::UnsupportedHashingAlgorithm),
    };

    let (ln, file_hash) = lines.next_line("file hash")?;
    if !file_hash.bytes().all(|b| 0x21 <= b && b <= 0x7E) {
        return Err(ManifestError::BadHash { line: ln });
    }

    // v1 ignores the per-chunk hashes (blank lines in v1), so they are never read.
    let chunk_hashes: Vec<String> = Vec::new();

    Ok(Manifest {
        version: 1,
        filename: filename.to_string(),
        filesize,
        peers,
        n_chunks,
        chunk_size,
        last_chunk_size,
        hash_alg,
        file_hash: file_hash.to_string(),
        chunk_hashes,
    })
}

// Parses manifest text: reads the version line, then dispatches to that version's parser.
pub fn parse_manifest(text: &str) -> Result<Manifest, ManifestError> {
    let mut lines = ContentLines::new(text);

    let (ln, line) = lines.next_line("version")?;
    let fields = split_fields(line, ln, "version", 1)?;
    let version: u8 = parse_uint(fields[0], ln, "version")?;

    match version {
        1 => parse_manifest_v1(&mut lines),
        _ => Err(ManifestError::UnsupportedVersion(version)),
    }
}

pub fn read_manifest(path: &str) -> Result<Manifest, ManifestError> {
    let text = read_limited(path)?;
    parse_manifest(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    const MAX: usize = 8 * 1024 * 1024;
    const PEERS: &str = "2;127.0.0.1:8080;10.0.0.5:9000";
    const CHUNKS: &str = "3;1000;500";
    // algorithm line + whole-file hash line; v1 does not read the per-chunk hash lines after them
    const HASHES: &str =
        "sha256\n9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08\n";

    // ---------- helpers ----------

    fn build(version: &str, name: &str, size: &str, peers: &str, chunks: &str) -> String {
        format!("{version}\n{name}\n{size}\n{peers}\n{chunks}\n{HASHES}")
    }
    fn valid() -> String {
        build("1", "8;test.bin", "2500", PEERS, CHUNKS)
    }
    fn named(name: &str) -> String {
        build(
            "1",
            &format!("{};{}", name.len(), name),
            "2500",
            PEERS,
            CHUNKS,
        )
    }
    fn with_version(v: &str) -> String {
        build(v, "8;test.bin", "2500", PEERS, CHUNKS)
    }
    fn with_size(s: &str) -> String {
        build("1", "8;test.bin", s, PEERS, CHUNKS)
    }
    fn with_peers(p: &str) -> String {
        build("1", "8;test.bin", "2500", p, CHUNKS)
    }
    fn with_chunks(c: &str) -> String {
        build("1", "8;test.bin", "2500", PEERS, c)
    }
    fn peers_line(n: usize) -> String {
        let mut s = n.to_string();
        for i in 0..n {
            s.push_str(&format!(";10.0.{}.{}:80", i / 256, i % 256));
        }
        s
    }
    fn ok(text: &str) -> Manifest {
        parse_manifest(text)
            .unwrap_or_else(|e| panic!("expected Ok, got Err({e:?})\ninput: {text:?}"))
    }
    macro_rules! assert_err {
        ($text:expr, $pat:pat) => {{
            let t: String = $text;
            match parse_manifest(&t) {
                Err(ref e) if matches!(e, $pat) => {}
                other => panic!(
                    "expected {}, got {:?}\ninput: {:?}",
                    stringify!($pat),
                    other,
                    t
                ),
            }
        }};
    }
    fn assert_any_err(text: &str) {
        assert!(
            parse_manifest(text).is_err(),
            "expected Err, got Ok for input: {text:?}"
        );
    }
    fn temp_file(tag: &str, bytes: &[u8]) -> String {
        let p = std::env::temp_dir().join(format!("mft_test_{}_{}", std::process::id(), tag));
        fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        p.to_string_lossy().into_owned()
    }

    // ---------- happy paths ----------

    #[test]
    fn accepts_valid_manifest() {
        let m = ok(&valid());
        assert_eq!(m.filename, "test.bin");
        assert_eq!(m.filesize, 2500);
        assert_eq!(m.n_chunks, 3);
        assert_eq!(m.chunk_size, 1000);
        assert_eq!(m.last_chunk_size, 500);
        assert_eq!(m.peers.len(), 2);
        assert_eq!(m.peers[0].ip, "127.0.0.1");
        assert_eq!(m.peers[0].port, 8080);
        assert_eq!(m.peers[1].ip, "10.0.0.5");
        assert_eq!(m.peers[1].port, 9000);
        assert!(matches!(m.hash_alg, HashAlgorithm::SHA256));
        assert_eq!(m.file_hash.len(), 64);
        assert!(m.chunk_hashes.is_empty()); // v1 ignores chunk hashes
    }

    #[test]
    fn accepts_crlf() {
        ok(&valid().replace('\n', "\r\n"));
    }

    #[test]
    fn accepts_mixed_line_endings() {
        ok(&format!(
            "1\r\n8;test.bin\n2500\r\n2;127.0.0.1:8080;10.0.0.5:9000\n3;1000;500\r\n{}",
            HASHES.replace('\n', "\r\n")
        ));
    }

    #[test]
    fn accepts_missing_trailing_newline() {
        ok(valid().trim_end_matches('\n'));
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let t = format!(
            "# top\n\n1\n# mid\n8;test.bin\n\n2500\n\n# x\n2;127.0.0.1:8080;10.0.0.5:9000\n3;1000;500\n\n# hashes\n{HASHES}"
        );
        assert_eq!(ok(&t).filesize, 2500);
    }

    #[test]
    fn v1_accepts_blank_chunk_hash_lines() {
        // manifest_1.mft: chunk hash lines are blank fields in v1
        let m = ok(&(valid() + "\n\n\n"));
        assert!(m.chunk_hashes.is_empty());
    }

    #[test]
    fn v1_ignores_chunk_hash_lines() {
        ok(&(valid() + "not-a-hash\n!!\n;;;\n  \n\t\n#c\n"));
    }

    #[test]
    fn hash_algorithm_names() {
        let with_alg = |alg: &str| format!("1\n8;test.bin\n2500\n{PEERS}\n{CHUNKS}\n{alg}\nabcd\n");
        assert!(matches!(
            ok(&with_alg("sha256")).hash_alg,
            HashAlgorithm::SHA256
        ));
        assert!(matches!(
            ok(&with_alg("blake3")).hash_alg,
            HashAlgorithm::BLAKE3
        ));
        for bad in ["SHA256", "md5", "sha-256", "sha256 ", " sha256", "sha256;"] {
            assert_err!(with_alg(bad), ManifestError::UnsupportedHashingAlgorithm);
        }
    }

    #[test]
    fn file_hash_must_be_a_single_printable_token() {
        let with_hash = |h: &str| format!("1\n8;test.bin\n2500\n{PEERS}\n{CHUNKS}\nsha256\n{h}\n");
        assert_eq!(ok(&with_hash("abcd")).file_hash, "abcd");
        for bad in [" abcd", "abcd ", "ab cd", "ab\tcd", "ab\rcd", "ab\x7fcd"] {
            assert_err!(with_hash(bad), ManifestError::BadHash { .. });
        }
    }

    #[test]
    fn accepts_single_chunk_and_minimums() {
        ok(&build("1", "1;a", "1", "1;1.2.3.4:1", "1;1;1"));
        ok(&build("1", "8;test.bin", "1000", PEERS, "1;1000;1000"));
        ok(&build("1", "8;test.bin", "1", PEERS, "1;1000;1"));
    }

    #[test]
    fn single_chunk_size_mismatch() {
        assert_err!(
            build("1", "8;test.bin", "1000", PEERS, "1;1000;1"),
            ManifestError::SizeMismatch
        );
        assert_err!(
            build("1", "8;test.bin", "1", PEERS, "1;1000;1000"),
            ManifestError::SizeMismatch
        );
    }

    #[test]
    fn accepts_maximums() {
        let m = ok(&build(
            "1",
            "8;test.bin",
            "4294836225",
            PEERS,
            "65535;65535;65535",
        ));
        assert_eq!(m.filesize, 4_294_836_225);
        assert_eq!(ok(&with_peers(&peers_line(255))).peers.len(), 255);
    }

    #[test]
    fn filename_length_boundaries() {
        assert_eq!(ok(&named(&"a".repeat(32))).filename.len(), 32);
        assert_eq!(ok(&named("my file.txt")).filename, "my file.txt");
        assert_eq!(ok(&named("..a")).filename, "..a");
        assert_err!(named(&"a".repeat(33)), ManifestError::BadFilename { .. });
    }

    // ---------- missing lines ----------

    #[test]
    fn missing_lines_report_which() {
        let full = valid();
        for (n, what) in [
            (0, "version"),
            (1, "file name"),
            (2, "file size"),
            (3, "peers"),
            (4, "chunk sizes"),
            (5, "hashing algorithm"),
            (6, "file hash"),
        ] {
            let t: String = full.lines().take(n).map(|l| format!("{l}\n")).collect();
            match parse_manifest(&t) {
                Err(ManifestError::MissingLine(w)) => assert_eq!(w, what),
                other => panic!("n={n}: expected MissingLine({what}), got {other:?}"),
            }
        }
    }

    #[test]
    fn only_comments_is_missing_version() {
        assert_err!("# a\n\n# b\n".into(), ManifestError::MissingLine("version"));
        assert_err!(String::new(), ManifestError::MissingLine("version"));
    }

    // ---------- version ----------

    #[test]
    fn version_errors() {
        assert_err!(with_version("2"), ManifestError::UnsupportedVersion(2));
        assert_err!(with_version("0"), ManifestError::UnsupportedVersion(0));
        assert_err!(with_version("256"), ManifestError::OutOfRange { .. });
        assert_err!(with_version("abc"), ManifestError::BadNumber { .. });
        assert_err!(with_version("-1"), ManifestError::BadNumber { .. });
        assert_err!(with_version("+1"), ManifestError::BadNumber { .. });
        assert_err!(with_version("1 "), ManifestError::BadNumber { .. });
        assert_err!(with_version(" 1"), ManifestError::BadNumber { .. });
        assert_err!(with_version("1;"), ManifestError::FieldCount { .. });
        assert_err!(with_version("1;1"), ManifestError::FieldCount { .. });
    }

    // ---------- file name ----------

    #[test]
    fn filename_errors() {
        assert_err!(
            build("1", "0;", "2500", PEERS, CHUNKS),
            ManifestError::BadFilename { .. }
        );
        assert_err!(
            build("1", "8;test.bin", "2500", PEERS, CHUNKS).replace("8;test.bin", "test.bin"),
            ManifestError::FieldCount { .. }
        );
        assert_err!(named("#abcd"), ManifestError::BadFilename { .. }); // rule 2
        assert_err!(named("a/b"), ManifestError::BadFilename { .. });
        assert_err!(named("a\\b"), ManifestError::BadFilename { .. });
        assert_err!(named(".."), ManifestError::BadFilename { .. });
        assert_err!(named("."), ManifestError::BadFilename { .. });
        assert_err!(named("a\tb"), ManifestError::BadFilename { .. });
        assert_err!(named("\u{e9}"), ManifestError::BadFilename { .. });
        assert_err!(named("a\x7fb"), ManifestError::BadFilename { .. });
    }

    #[test]
    fn filename_length_prefix_errors() {
        let b = |n: &str| build("1", n, "2500", PEERS, CHUNKS);
        assert_err!(b("3;ab"), ManifestError::BadFilename { .. }); // prefix > actual
        assert_err!(b("1;ab"), ManifestError::BadFilename { .. }); // prefix < actual
        assert_err!(b("x;ab"), ManifestError::BadNumber { .. });
        assert_err!(b("-2;ab"), ManifestError::BadNumber { .. });
        assert_err!(b("256;ab"), ManifestError::OutOfRange { .. });
        assert_err!(b(" 2;ab"), ManifestError::BadNumber { .. });
    }

    // ---------- file size ----------

    #[test]
    fn file_size_errors() {
        assert_err!(with_size("0"), ManifestError::SizeMismatch);
        assert_err!(with_size("2499"), ManifestError::SizeMismatch);
        assert_err!(with_size("2501"), ManifestError::SizeMismatch);
        assert_err!(with_size("-1"), ManifestError::BadNumber { .. });
        assert_err!(with_size("+2500"), ManifestError::BadNumber { .. });
        assert_err!(with_size("1e3"), ManifestError::BadNumber { .. });
        assert_err!(with_size("2500 "), ManifestError::BadNumber { .. });
        assert_err!(with_size(" 2500"), ManifestError::BadNumber { .. });
        assert_err!(with_size("4294967296"), ManifestError::OutOfRange { .. });
    }

    // ---------- peers ----------

    #[test]
    fn peer_count_errors() {
        assert_err!(with_peers("0"), ManifestError::OutOfRange { .. });
        assert_err!(
            with_peers(&peers_line(256)),
            ManifestError::OutOfRange { .. }
        );
        assert_err!(with_peers("x;1.2.3.4:80"), ManifestError::BadNumber { .. });
        assert_err!(with_peers("-1;1.2.3.4:80"), ManifestError::BadNumber { .. });
        assert_err!(with_peers("2;1.2.3.4:80"), ManifestError::FieldCount { .. });
        assert_err!(
            with_peers("1;1.2.3.4:80;5.6.7.8:80"),
            ManifestError::FieldCount { .. }
        );
        assert_err!(
            with_peers("1;1.2.3.4:80;"),
            ManifestError::FieldCount { .. }
        );
    }

    #[test]
    fn peer_entry_errors() {
        for bad in [
            "1;1.2.3.4",
            "1;1.2.3.4:",
            "1;1.2.3.4:65536",
            "1;1.2.3.4:-1",
            "1;256.1.1.1:80",
            "1;1.2.3:80",
            "1;[::1]:80",
            "1;localhost:80",
            "1;1.2.3.4: 80",
            "1; 1.2.3.4:80",
            "1;:80",
        ] {
            assert_err!(with_peers(bad), ManifestError::BadPeer { .. });
        }
    }

    // Not stated in manifest_1.mft, but enforced by parse_peeer.
    #[test]
    fn port_zero_rejected() {
        assert_err!(with_peers("1;1.2.3.4:0"), ManifestError::BadPeer { .. });
    }

    #[test]
    fn peer_error_reports_entry_index_and_line() {
        let t = "# a\n# b\n1\n8;test.bin\n2500\n2;127.0.0.1:8080;bad\n3;1000;500\n".to_string();
        assert_err!(t, ManifestError::BadPeer { line: 6, entry: 2 });
    }

    // ---------- chunks ----------

    #[test]
    fn chunk_errors() {
        assert_err!(with_chunks("0;1000;500"), ManifestError::OutOfRange { .. });
        assert_err!(with_chunks("3;0;500"), ManifestError::OutOfRange { .. });
        assert_err!(with_chunks("3;1000;0"), ManifestError::BadChunkSizes { .. });
        assert_err!(
            with_chunks("3;1000;1001"),
            ManifestError::BadChunkSizes { .. }
        );
        assert_err!(
            with_chunks("65536;1000;500"),
            ManifestError::OutOfRange { .. }
        );
        assert_err!(with_chunks("3;65536;500"), ManifestError::OutOfRange { .. });
        assert_err!(
            with_chunks("3;1000;65536"),
            ManifestError::OutOfRange { .. }
        );
        assert_err!(with_chunks("3;1000"), ManifestError::FieldCount { .. });
        assert_err!(
            with_chunks("3;1000;500;1"),
            ManifestError::FieldCount { .. }
        );
        assert_err!(with_chunks("3;1000;500;"), ManifestError::FieldCount { .. });
        assert_err!(with_chunks("3; 1000;500"), ManifestError::BadNumber { .. });
        assert_err!(with_chunks("3;1000;500 "), ManifestError::BadNumber { .. });
        assert_err!(with_chunks("a;1000;500"), ManifestError::BadNumber { .. });
        assert_err!(with_chunks("2;1000;500"), ManifestError::SizeMismatch);
    }

    // ---------- whitespace / line endings (rules 9, 10) ----------

    #[test]
    fn leading_whitespace_rejected_on_every_line() {
        let lines: Vec<String> = valid().lines().map(String::from).collect();
        for i in 0..lines.len() {
            for pad in [" ", "\t"] {
                let t: String = lines
                    .iter()
                    .enumerate()
                    .map(|(j, l)| {
                        if i == j {
                            format!("{pad}{l}\n")
                        } else {
                            format!("{l}\n")
                        }
                    })
                    .collect();
                assert_any_err(&t);
            }
        }
    }

    #[test]
    fn whitespace_around_separators_rejected() {
        assert_any_err(&with_peers("2;127.0.0.1:8080 ;10.0.0.5:9000"));
        assert_any_err(&with_chunks("3 ;1000;500"));
        assert_any_err(&build("1", "8 ;test.bin", "2500", PEERS, CHUNKS));
    }

    #[test]
    fn indented_comment_is_not_a_comment() {
        assert_any_err(&format!(" # c\n{}", valid()));
    }

    #[test]
    fn lone_cr_rejected() {
        assert_any_err(&valid().replace('\n', "\r")); // CR as terminator
        assert_any_err(&valid().replace('\n', "\r\r\n")); // CR CR LF
        assert_any_err(&valid().replacen("2500", "25\r00", 1)); // CR mid-field
        assert_any_err(&valid().replacen("1\n", "1\r", 1)); // CR then content
        assert_any_err(&valid().replacen("test.bin", "test\rbin", 1));
    }

    // ---------- read_manifest / read_limited ----------

    #[test]
    fn read_manifest_ok() {
        let p = temp_file("ok", valid().as_bytes());
        let r = read_manifest(&p);
        fs::remove_file(&p).ok();
        assert_eq!(r.unwrap().filename, "test.bin");
    }

    #[test]
    fn read_manifest_missing_file_is_io_error() {
        let p = std::env::temp_dir().join("mft_definitely_missing_file.mft");
        assert!(matches!(
            read_manifest(p.to_str().unwrap()),
            Err(ManifestError::Io(_))
        ));
    }

    #[test]
    fn read_manifest_rejects_non_ascii() {
        let mut bytes = valid().into_bytes();
        bytes.extend_from_slice("# \u{e9}\n".as_bytes());
        let p = temp_file("nonascii", &bytes);
        let r = read_manifest(&p);
        fs::remove_file(&p).ok();
        assert!(matches!(r, Err(ManifestError::NotAscii)));
    }

    #[test]
    fn read_manifest_rejects_invalid_utf8_bytes() {
        let mut bytes = valid().into_bytes();
        bytes.push(0xFF);
        let p = temp_file("badutf8", &bytes);
        let r = read_manifest(&p);
        fs::remove_file(&p).ok();
        assert!(matches!(r, Err(ManifestError::NotAscii)));
    }

    #[test]
    fn read_manifest_size_limit_boundary() {
        let mut s = valid();
        s.push('#');
        s.extend(std::iter::repeat('a').take(MAX - s.len()));
        assert_eq!(s.len(), MAX);

        let p = temp_file("exact", s.as_bytes());
        let r = read_manifest(&p);
        fs::remove_file(&p).ok();
        assert!(r.is_ok(), "exactly MAX bytes must be accepted, got {r:?}");

        s.push('a');
        let p = temp_file("over", s.as_bytes());
        let r = read_manifest(&p);
        fs::remove_file(&p).ok();
        assert!(matches!(r, Err(ManifestError::TooLarge)));
    }

    // ---------- Display ----------

    #[test]
    fn error_display_messages() {
        assert_eq!(
            ManifestError::TooLarge.to_string(),
            "manifest exceeds 8388608 bytes"
        );
        assert_eq!(
            ManifestError::BadPeer { line: 6, entry: 2 }.to_string(),
            "line 6: peer entry 2 is not a valid ip:port"
        );
        assert_eq!(
            ManifestError::UnsupportedVersion(2).to_string(),
            "unsupported manifest version 2"
        );
    }
}
