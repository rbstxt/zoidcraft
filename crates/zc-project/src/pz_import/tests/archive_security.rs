use super::*;

#[test]
fn pz_import_rejects_path_traversal() {
    use std::io::Write as _;
    let mut header = tar::Header::new_gnu();
    let name = b"../escape";
    header.as_gnu_mut().expect("gnu header").name[..name.len()].copy_from_slice(name);
    header.set_size(2);
    header.set_mode(0o644);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_cksum();

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(header.as_bytes()).expect("header");
    let mut block = [0u8; 512];
    block[..2].copy_from_slice(b"{}");
    encoder.write_all(&block).expect("data");
    encoder.write_all(&[0u8; 1024]).expect("eof");
    let evil = encoder.finish().expect("gzip");

    assert!(matches!(
        import_pz_from_bytes(&evil),
        Err(ProjectError::InvalidArchivePath(_))
    ));
}
