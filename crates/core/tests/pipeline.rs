use std::{cell::Cell, fs, path::Path, sync::Arc};
use vertex_core::{
    Availability, CancelToken, CollisionPolicy, Converter, Format, Options, Registry, VertexError,
};

struct TestWriter(Option<&'static [u8]>);

impl Converter for TestWriter {
    fn name(&self) -> &'static str {
        "test writer"
    }
    fn sources(&self) -> &[Format] {
        &[Format::Txt]
    }
    fn targets(&self, _: Format) -> Vec<Format> {
        vec![Format::Jpg, Format::Txt, Format::Json, Format::Xml]
    }
    fn available(&self) -> Availability {
        Availability::Ok
    }
    fn convert(
        &self,
        _: &Path,
        path: &Path,
        _: &Options,
        progress: &dyn Fn(f32),
        _: &CancelToken,
    ) -> vertex_core::Result<()> {
        if let Some(data) = self.0 {
            fs::write(path, data).unwrap();
        }
        progress(1.0);
        Ok(())
    }
}

#[test]
fn failed_validation_preserves_destination_and_never_reports_completion() {
    for data in [None, Some(&b""[..]), Some(&b"partial"[..])] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("source.txt");
        let destination = dir.path().join("source.jpg");
        fs::write(&input, "source").unwrap();
        fs::write(&destination, "previous").unwrap();
        let mut registry = Registry::new();
        registry.register(Arc::new(TestWriter(data)));
        let opts = Options {
            collision_policy: CollisionPolicy::Overwrite,
            ..Default::default()
        };
        let result = registry.convert(
            &input,
            Format::Jpg,
            &opts,
            &|p| assert!(p < 1.0),
            &CancelToken::new(),
        );
        assert!(matches!(
            result,
            Err(VertexError::InvalidOutput { .. } | VertexError::Io { .. })
        ));
        assert_eq!(fs::read(destination).unwrap(), b"previous");
        assert_eq!(fs::read(input).unwrap(), b"source");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}

#[test]
fn empty_text_is_valid_only_when_created_and_completion_follows_publication() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.txt");
    let dest = dir.path().join("input (1).txt");
    fs::write(&input, "text").unwrap();
    let mut missing = Registry::new();
    missing.register(Arc::new(TestWriter(None)));
    assert!(missing
        .convert(
            &input,
            Format::Txt,
            &Options::default(),
            &|_| {},
            &CancelToken::new()
        )
        .is_err());
    let mut valid = Registry::new();
    valid.register(Arc::new(TestWriter(Some(b""))));
    let completed = Cell::new(0);
    valid
        .convert(
            &input,
            Format::Txt,
            &Options::default(),
            &|p| {
                if p == 1.0 {
                    assert_eq!(fs::read(&dest).unwrap(), b"");
                    completed.set(completed.get() + 1);
                }
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(completed.get(), 1);
}

#[test]
fn cancellation_after_encoding_discards_staged_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.txt");
    fs::write(&input, "source").unwrap();
    let mut registry = Registry::new();
    registry.register(Arc::new(TestWriter(Some(b"complete"))));
    let token = CancelToken::new();
    let result = registry.convert(
        &input,
        Format::Txt,
        &Options::default(),
        &|p| {
            assert!(p < 1.0);
            token.cancel();
        },
        &token,
    );
    assert!(matches!(result, Err(VertexError::Cancelled)));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn streaming_tables_validate_utf8_and_enforce_size_before_allocating() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("table.csv");
    fs::write(&input, b"header\n\xff\n").unwrap();
    for target in [Format::Tsv, Format::Json] {
        assert!(Registry::default()
            .convert(
                &input,
                target,
                &Options::default(),
                &|_| {},
                &CancelToken::new()
            )
            .is_err());
    }
    let file = fs::File::create(&input).unwrap();
    file.set_len(64 * 1024 * 1024 + 1).unwrap();
    drop(file);
    assert!(Registry::default()
        .convert(
            &input,
            Format::Tsv,
            &Options::default(),
            &|_| {},
            &CancelToken::new()
        )
        .is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn naming_preserves_native_bytes_and_skips_dangling_links() {
    use std::ffi::OsStr;
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join(OsStr::from_bytes(b"n\xff.tar.gz"));
    fs::write(&input, b"").unwrap();
    symlink("absent", dir.path().join(OsStr::from_bytes(b"n\xff.zip"))).unwrap();
    let dest = vertex_core::resolve_target_path(&input, Format::Zip, &Options::default()).unwrap();
    assert_eq!(dest.file_name().unwrap().as_bytes(), b"n\xff (1).zip");
}

#[test]
fn structured_output_must_be_one_complete_document() {
    for (format, data) in [
        (Format::Json, &b"[1,2"[..]),
        (Format::Xml, b"<doc>"),
        (Format::Xml, b"<a/><b/>"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("structured.txt");
        fs::write(&input, "text").unwrap();
        let mut registry = Registry::new();
        registry.register(Arc::new(TestWriter(Some(data))));
        assert!(matches!(
            registry.convert(
                &input,
                format,
                &Options::default(),
                &|_| {},
                &CancelToken::new()
            ),
            Err(VertexError::InvalidOutput { .. })
        ));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn truncated_gzip_trailer_cannot_commit_an_apparently_complete_tar() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("folder.tar.gz");
    let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gzip);
    let mut header = tar::Header::new_gnu();
    header.set_size(5);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, "entry", &b"hello"[..])
        .unwrap();
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    fs::File::create(&input)
        .unwrap()
        .write_all(&bytes[..bytes.len() - 4])
        .unwrap();
    assert!(Registry::default()
        .convert(
            &input,
            Format::Zip,
            &Options::default(),
            &|_| {},
            &CancelToken::new()
        )
        .is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
