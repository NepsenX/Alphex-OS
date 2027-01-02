use super::*;
use std::cell::RefCell;
use std::rc::Rc;

struct Disk {
    block_size: usize,
    blocks: Vec<[u8; BLOCK_SIZE]>,
    flushes: usize,
    fail_read: bool,
    fail_write: bool,
    fail_flush: bool,
}

impl Disk {
    fn new(blocks: usize) -> Self {
        Self {
            block_size: BLOCK_SIZE,
            blocks: vec![[0u8; BLOCK_SIZE]; blocks],
            flushes: 0,
            fail_read: false,
            fail_write: false,
            fail_flush: false,
        }
    }
}

struct TestDevice {
    disk: Rc<RefCell<Disk>>,
}

impl BlockDevice for TestDevice {
    fn block_size(&self) -> usize {
        self.disk.borrow().block_size
    }

    fn block_count(&self) -> usize {
        self.disk.borrow().blocks.len()
    }

    fn read_block(&mut self, index: u32, buf: &mut [u8]) -> Result<(), DeviceError> {
        let disk = &mut *self.disk.borrow_mut();
        if disk.block_size != BLOCK_SIZE || buf.len() != disk.block_size {
            return Err(DeviceError::InvalidBuffer);
        }
        if disk.fail_read {
            return Err(DeviceError::Io);
        }
        let idx = usize::try_from(index).map_err(|_| DeviceError::OutOfBounds)?;
        let block = disk.blocks.get(idx).ok_or(DeviceError::OutOfBounds)?;
        buf.copy_from_slice(block);
        Ok(())
    }

    fn write_block(&mut self, index: u32, buf: &[u8]) -> Result<(), DeviceError> {
        let disk = &mut *self.disk.borrow_mut();
        if disk.block_size != BLOCK_SIZE || buf.len() != disk.block_size {
            return Err(DeviceError::InvalidBuffer);
        }
        if disk.fail_write {
            return Err(DeviceError::Io);
        }
        let idx = usize::try_from(index).map_err(|_| DeviceError::OutOfBounds)?;
        let block = disk.blocks.get_mut(idx).ok_or(DeviceError::OutOfBounds)?;
        block.copy_from_slice(buf);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        let disk = &mut *self.disk.borrow_mut();
        if disk.fail_flush {
            return Err(DeviceError::Io);
        }
        disk.flushes += 1;
        Ok(())
    }
}

fn disk_with(blocks: usize) -> Rc<RefCell<Disk>> {
    Rc::new(RefCell::new(Disk::new(blocks)))
}

fn device(disk: &Rc<RefCell<Disk>>) -> TestDevice {
    TestDevice {
        disk: Rc::clone(disk),
    }
}

fn fixture(blocks: usize) -> (Rc<RefCell<Disk>>, PersistFs<TestDevice>) {
    let disk = disk_with(blocks);
    let fs = PersistFs::format(device(&disk)).expect("format fixture");
    (disk, fs)
}

fn remount(disk: &Rc<RefCell<Disk>>) -> Result<PersistFs<TestDevice>, FsError> {
    PersistFs::mount(device(disk))
}

fn fix_superblock_crc(disk: &Rc<RefCell<Disk>>) {
    let mut d = disk.borrow_mut();
    let crc = crc32(&d.blocks[0][..CRC_OFFSET]);
    put_u32(&mut d.blocks[0], CRC_OFFSET, crc);
}

fn put_file(fs: &mut PersistFs<TestDevice>, path: &str, data: &[u8]) {
    fs.create(path).expect("create");
    fs.write(path, 0, data).expect("write");
    fs.flush().expect("flush");
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn assert_accounting(fs: &PersistFs<TestDevice>) {
    let used: u32 = fs.list().map(|s| s.blocks).sum();
    assert_eq!(fs.free_blocks(), fs.total_blocks() - 1 - used);
}

fn table_field(disk: &Rc<RefCell<Disk>>, entry: usize, offset: usize, value: u32) {
    let mut d = disk.borrow_mut();
    let base = TABLE_OFFSET + entry * ENTRY_SIZE;
    put_u32(&mut d.blocks[0], base + offset, value);
    let crc = crc32(&d.blocks[0][..CRC_OFFSET]);
    put_u32(&mut d.blocks[0], CRC_OFFSET, crc);
}

#[test]
fn format_writes_valid_empty_filesystem() {
    let (disk, fs) = fixture(8);
    assert_eq!(fs.total_blocks(), 8);
    assert_eq!(fs.free_blocks(), 7);
    assert_eq!(fs.file_count(), 0);
    assert!(!fs.is_dirty());
    assert_eq!(fs.list().count(), 0);
    drop(fs);
    let mounted = remount(&disk).expect("mount after format");
    assert_eq!(mounted.file_count(), 0);
    assert_eq!(mounted.free_blocks(), 7);
    assert!(!mounted.is_dirty());
}

#[test]
fn format_is_deterministic_and_reports_caps() {
    let d1 = disk_with(8);
    let d2 = disk_with(8);
    let f1 = PersistFs::format(device(&d1)).unwrap();
    drop(f1);
    let f2 = PersistFs::format(device(&d2)).unwrap();
    drop(f2);
    let b1 = d1.borrow().blocks[0];
    let b2 = d2.borrow().blocks[0];
    assert_eq!(b1, b2);
    assert_eq!(&b1[0..8], &MAGIC);
    assert_eq!(get_u32(&b1, 8), VERSION);
    assert_eq!(get_u32(&b1, 12), BLOCK_SIZE as u32);
    assert_eq!(get_u32(&b1, 16), 8);
    assert_eq!(get_u32(&b1, 20), MAX_FILES as u32);
    assert_eq!(get_u32(&b1, 24), ENTRY_SIZE as u32);
    assert_eq!(get_u32(&b1, 28), 0);
    assert_eq!(get_u32(&b1, 32), 7);
    assert_eq!(get_u32(&b1, 36), 0);
    assert!(b1[TABLE_END..CRC_OFFSET].iter().all(|&b| b == 0));
    assert_eq!(get_u32(&b1, CRC_OFFSET), crc32(&b1[..CRC_OFFSET]));
}

#[test]
fn format_rejects_device_smaller_than_two_blocks() {
    for blocks in [0usize, 1] {
        let disk = disk_with(blocks);
        assert_eq!(
            PersistFs::format(device(&disk)).unwrap_err(),
            FsError::InvalidDevice
        );
    }
}

#[test]
fn format_rejects_device_larger_than_max() {
    let disk = disk_with(MAX_DEVICE_BLOCKS + 1);
    assert_eq!(
        PersistFs::format(device(&disk)).unwrap_err(),
        FsError::InvalidDevice
    );
}

#[test]
fn format_rejects_wrong_block_size() {
    for size in [512usize, 1024, 8192] {
        let disk = disk_with(8);
        disk.borrow_mut().block_size = size;
        assert_eq!(
            PersistFs::format(device(&disk)).unwrap_err(),
            FsError::InvalidDevice
        );
    }
}

#[test]
fn mount_rejects_unformatted_device() {
    let disk = disk_with(8);
    assert_eq!(remount(&disk).unwrap_err(), FsError::InvalidMagic);
}

#[test]
fn mount_rejects_bad_magic() {
    let (disk, fs) = fixture(8);
    drop(fs);
    disk.borrow_mut().blocks[0][0] ^= 0x01;
    assert_eq!(remount(&disk).unwrap_err(), FsError::InvalidMagic);
}

#[test]
fn mount_rejects_unsupported_version() {
    let (disk, fs) = fixture(8);
    drop(fs);
    {
        let mut d = disk.borrow_mut();
        put_u32(&mut d.blocks[0], 8, 2);
    }
    fix_superblock_crc(&disk);
    assert_eq!(remount(&disk).unwrap_err(), FsError::UnsupportedVersion);
}

#[test]
fn mount_rejects_bad_superblock_checksum() {
    let (disk, fs) = fixture(8);
    drop(fs);
    disk.borrow_mut().blocks[0][12] ^= 0x01;
    assert_eq!(remount(&disk).unwrap_err(), FsError::BadChecksum);
}

#[test]
fn mount_rejects_truncated_or_mismatched_device() {
    let (disk, fs) = fixture(8);
    drop(fs);
    disk.borrow_mut().blocks.truncate(6);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptSuperblock);
}

#[test]
fn mount_rejects_device_with_wrong_block_size() {
    let (disk, fs) = fixture(8);
    drop(fs);
    disk.borrow_mut().block_size = 1024;
    assert_eq!(remount(&disk).unwrap_err(), FsError::InvalidDevice);
}

#[test]
fn mount_rejects_nonzero_header_padding() {
    let (disk, fs) = fixture(8);
    drop(fs);
    disk.borrow_mut().blocks[0][1000] = 0xAA;
    fix_superblock_crc(&disk);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptSuperblock);
}

#[test]
fn mount_rejects_inconsistent_free_block_accounting() {
    let (disk, fs) = fixture(8);
    drop(fs);
    {
        let mut d = disk.borrow_mut();
        put_u32(&mut d.blocks[0], 32, 0);
    }
    fix_superblock_crc(&disk);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_file_count_mismatch() {
    let (disk, fs) = fixture(8);
    drop(fs);
    {
        let mut d = disk.borrow_mut();
        put_u32(&mut d.blocks[0], 28, 1);
    }
    fix_superblock_crc(&disk);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_overlapping_entries() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"one");
    put_file(&mut fs, "/b", b"two");
    drop(fs);
    let first_start = {
        let d = disk.borrow();
        get_u32(&d.blocks[0], TABLE_OFFSET + 16)
    };
    table_field(&disk, 1, 16, first_start);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_duplicate_paths() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"one");
    put_file(&mut fs, "/b", b"two");
    drop(fs);
    {
        let mut d = disk.borrow_mut();
        let base = TABLE_OFFSET + ENTRY_SIZE;
        let raw = &mut d.blocks[0][base..base + ENTRY_SIZE];
        raw[32..32 + MAX_PATH].fill(0);
        raw[32] = b'/';
        raw[33] = b'a';
        put_u32(raw, 4, 2);
        let crc = crc32(&d.blocks[0][..CRC_OFFSET]);
        put_u32(&mut d.blocks[0], CRC_OFFSET, crc);
    }
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_entry_data_out_of_bounds() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"one");
    drop(fs);
    let total = disk.borrow().blocks.len() as u32;
    table_field(&disk, 0, 16, total);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);

    let (disk2, mut fs2) = fixture(8);
    put_file(&mut fs2, "/a", b"one");
    drop(fs2);
    table_field(&disk2, 0, 16, 0);
    assert_eq!(remount(&disk2).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_entry_block_count_out_of_bounds() {
    let (disk, mut fs) = fixture(4);
    put_file(&mut fs, "/a", b"one");
    drop(fs);
    table_field(&disk, 0, 16, 4);
    table_field(&disk, 0, 12, 2);
    table_field(&disk, 0, 8, (BLOCK_SIZE + 1) as u32);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_invalid_entry_paths() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"one");
    drop(fs);
    {
        let mut d = disk.borrow_mut();
        let raw = &mut d.blocks[0][TABLE_OFFSET..TABLE_OFFSET + ENTRY_SIZE];
        raw[32..32 + MAX_PATH].fill(0);
        raw[32] = b'/';
        put_u32(raw, 4, 1);
        let crc = crc32(&d.blocks[0][..CRC_OFFSET]);
        put_u32(&mut d.blocks[0], CRC_OFFSET, crc);
    }
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);

    let (disk2, mut fs2) = fixture(8);
    put_file(&mut fs2, "/a", b"one");
    drop(fs2);
    {
        let mut d = disk2.borrow_mut();
        let raw = &mut d.blocks[0][TABLE_OFFSET..TABLE_OFFSET + ENTRY_SIZE];
        raw[32..32 + MAX_PATH].fill(0);
        raw[32] = b'a';
        put_u32(raw, 4, 1);
        let crc = crc32(&d.blocks[0][..CRC_OFFSET]);
        put_u32(&mut d.blocks[0], CRC_OFFSET, crc);
    }
    assert_eq!(remount(&disk2).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_size_block_count_mismatch() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", &pattern(5000, 1));
    drop(fs);
    table_field(&disk, 0, 12, 1);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptFileTable);
}

#[test]
fn mount_rejects_entry_checksum_mismatch() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"hello");
    drop(fs);
    let old = {
        let d = disk.borrow();
        get_u32(&d.blocks[0], TABLE_OFFSET + 20)
    };
    table_field(&disk, 0, 20, old ^ 1);
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptData);
}

#[test]
fn mount_rejects_corrupt_file_data() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", &pattern(5000, 7));
    drop(fs);
    disk.borrow_mut().blocks[1][0] ^= 0xFF;
    assert_eq!(remount(&disk).unwrap_err(), FsError::CorruptData);

    let (disk2, mut fs2) = fixture(8);
    put_file(&mut fs2, "/a", &pattern(5000, 7));
    drop(fs2);
    disk2.borrow_mut().blocks[2][5000 - BLOCK_SIZE - 1] ^= 0x01;
    assert_eq!(remount(&disk2).unwrap_err(), FsError::CorruptData);
}

#[test]
fn mount_ignores_tampered_bytes_past_logical_eof() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"abc");
    drop(fs);
    disk.borrow_mut().blocks[1][100] = 0x55;
    let mut mounted = remount(&disk).expect("tail bytes outside size are ignored");
    let mut buf = [0u8; 8];
    assert_eq!(mounted.read("/a", 0, &mut buf).unwrap(), 3);
    assert_eq!(&buf[..3], b"abc");
}

#[test]
fn create_and_stat_empty_file() {
    let (disk, mut fs) = fixture(8);
    fs.create("/a").unwrap();
    assert!(fs.is_dirty());
    let st = fs.stat("/a").unwrap();
    assert_eq!(st.path, "/a");
    assert_eq!(st.size, 0);
    assert_eq!(st.blocks, 0);
    assert_eq!(st.first_block, None);
    assert_eq!(st.checksum, 0);
    assert_eq!(fs.file_count(), 1);
    assert_eq!(fs.free_blocks(), 7);
    fs.flush().unwrap();
    assert!(!fs.is_dirty());
    drop(fs);
    let mounted = remount(&disk).unwrap();
    let st = mounted.stat("/a").unwrap();
    assert_eq!(st.size, 0);
    assert_eq!(st.blocks, 0);
    assert_eq!(st.first_block, None);
    assert_eq!(st.checksum, 0);
}

#[test]
fn create_rejects_duplicate() {
    let (_, mut fs) = fixture(8);
    fs.create("/a").unwrap();
    assert_eq!(fs.create("/a").unwrap_err(), FsError::AlreadyExists);
    fs.write("/a", 0, b"data").unwrap();
    assert_eq!(fs.create("/a").unwrap_err(), FsError::AlreadyExists);
    assert_eq!(fs.file_count(), 1);
}

#[test]
fn create_rejects_invalid_paths() {
    let (_, mut fs) = fixture(8);
    let too_long = format!("/{}", "a".repeat(MAX_PATH));
    let invalid = [
        "",
        "a",
        "a/b",
        "/",
        "//a",
        "/a/",
        "/a//b",
        "/./a",
        "/a/../b",
        "/a\0b",
        "/.",
        "/..",
        too_long.as_str(),
    ];
    for path in invalid {
        assert_eq!(
            fs.create(path).unwrap_err(),
            FsError::InvalidPath,
            "path {path:?}"
        );
        assert_eq!(fs.stat(path).unwrap_err(), FsError::InvalidPath);
    }
    assert_eq!(fs.file_count(), 0);
    assert!(!fs.is_dirty());
}

#[test]
fn path_max_length_boundary() {
    let (disk, mut fs) = fixture(8);
    let max_path = format!("/{}", "a".repeat(MAX_PATH - 1));
    assert_eq!(max_path.len(), MAX_PATH);
    let over_path = format!("{max_path}a");
    assert_eq!(over_path.len(), MAX_PATH + 1);
    fs.create(&max_path).unwrap();
    fs.write(&max_path, 0, b"x").unwrap();
    assert_eq!(fs.stat(&max_path).unwrap().size, 1);
    assert_eq!(fs.create(&over_path).unwrap_err(), FsError::InvalidPath);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(&mounted.stat(&max_path).unwrap().path, &max_path);
}

#[test]
fn create_until_table_full_then_remove_reuses_slot() {
    let (disk, mut fs) = fixture(8);
    for i in 0..MAX_FILES {
        let path = format!("/f{i}");
        fs.create(&path).unwrap();
    }
    assert_eq!(fs.file_count(), MAX_FILES);
    assert_eq!(fs.create("/overflow").unwrap_err(), FsError::NoSpace);
    fs.remove("/f3").unwrap();
    assert_eq!(fs.file_count(), MAX_FILES - 1);
    fs.create("/replacement").unwrap();
    assert_eq!(fs.file_count(), MAX_FILES);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.file_count(), MAX_FILES);
    assert!(mounted.stat("/replacement").is_ok());
    assert_eq!(mounted.stat("/f3").unwrap_err(), FsError::NotFound);
}

#[test]
fn write_read_roundtrip_single_block() {
    let (disk, mut fs) = fixture(8);
    fs.create("/hello").unwrap();
    assert_eq!(fs.write("/hello", 0, b"hello world").unwrap(), 11);
    assert_eq!(fs.free_blocks(), 6);
    let st = fs.stat("/hello").unwrap();
    assert_eq!(st.size, 11);
    assert_eq!(st.blocks, 1);
    assert_eq!(st.first_block, Some(1));
    assert_eq!(st.checksum, crc32(b"hello world"));

    let mut buf = [0u8; 32];
    assert_eq!(fs.read("/hello", 0, &mut buf).unwrap(), 11);
    assert_eq!(&buf[..11], b"hello world");
    assert_eq!(fs.read("/hello", 6, &mut buf).unwrap(), 5);
    assert_eq!(&buf[..5], b"world");
    assert_eq!(fs.read("/hello", 11, &mut buf).unwrap(), 0);
    fs.flush().unwrap();
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    let mut buf = [0u8; 32];
    assert_eq!(mounted.read("/hello", 0, &mut buf).unwrap(), 11);
    assert_eq!(&buf[..11], b"hello world");
}

#[test]
fn read_partial_and_boundaries() {
    let (_, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    fs.write("/f", 0, b"abcdefghij").unwrap();
    let mut buf = [0u8; 16];
    assert_eq!(fs.read("/f", 3, &mut buf[..4]).unwrap(), 4);
    assert_eq!(&buf[..4], b"defg");
    assert_eq!(fs.read("/f", 0, &mut buf[..3]).unwrap(), 3);
    assert_eq!(&buf[..3], b"abc");
    assert_eq!(fs.read("/f", 6, &mut buf).unwrap(), 4);
    assert_eq!(&buf[..4], b"ghij");
    assert_eq!(fs.read("/f", 10, &mut buf).unwrap(), 0);
    assert_eq!(fs.read("/f", 5, &mut []).unwrap(), 0);
    assert_eq!(fs.read("/f", 11, &mut buf).unwrap_err(), FsError::InvalidOffset);
}

#[test]
fn write_spans_blocks_and_partial_tail() {
    let (disk, mut fs) = fixture(8);
    let data = pattern(2 * BLOCK_SIZE + 100, 3);
    fs.create("/big").unwrap();
    assert_eq!(fs.write("/big", 0, &data).unwrap(), data.len());
    let st = fs.stat("/big").unwrap();
    assert_eq!(st.size, data.len() as u32);
    assert_eq!(st.blocks, 3);
    assert_eq!(st.first_block, Some(1));
    assert_eq!(st.checksum, crc32(&data));
    assert_eq!(fs.free_blocks(), 7 - 3);
    let mut out = vec![0u8; data.len() + 10];
    assert_eq!(fs.read("/big", 0, &mut out).unwrap(), data.len());
    assert_eq!(&out[..data.len()], &data[..]);
    assert!(disk.borrow().blocks[3][100..].iter().all(|&b| b == 0));
    fs.flush().unwrap();
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    let mut again = vec![0u8; data.len()];
    assert_eq!(mounted.read("/big", 0, &mut again).unwrap(), data.len());
    assert_eq!(again, data);
}

#[test]
fn overwrite_middle_preserves_neighbors() {
    let (_, mut fs) = fixture(8);
    let mut expected = pattern(2 * BLOCK_SIZE + 50, 9);
    fs.create("/f").unwrap();
    fs.write("/f", 0, &expected).unwrap();
    let patch = pattern(20, 200);
    let off = BLOCK_SIZE + 10;
    assert_eq!(fs.write("/f", off as u32, &patch).unwrap(), patch.len());
    expected[off..off + 20].copy_from_slice(&patch);
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size as usize, expected.len());
    assert_eq!(st.blocks, 3);
    assert_eq!(st.checksum, crc32(&expected));
    let mut out = vec![0u8; expected.len()];
    assert_eq!(fs.read("/f", 0, &mut out).unwrap(), expected.len());
    assert_eq!(out, expected);
    assert_eq!(fs.free_blocks(), 4);
}

#[test]
fn overwrite_extend_grows_file() {
    let (_, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    let head = pattern(90, 5);
    fs.write("/f", 0, &head).unwrap();
    let tail = pattern(50, 77);
    assert_eq!(fs.write("/f", 90, &tail).unwrap(), 50);
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size, 140);
    assert_eq!(st.blocks, 1);
    let mut expected = Vec::new();
    expected.extend_from_slice(&head);
    expected.extend_from_slice(&tail);
    assert_eq!(st.checksum, crc32(&expected));
    let mut out = vec![0u8; 140];
    assert_eq!(fs.read("/f", 0, &mut out).unwrap(), 140);
    assert_eq!(out, expected);
}

#[test]
fn write_zero_length_is_noop() {
    let (_, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    fs.flush().unwrap();
    assert_eq!(fs.write("/f", 0, &[]).unwrap(), 0);
    assert!(!fs.is_dirty());
    assert_eq!(fs.write("/f", 1, &[]).unwrap_err(), FsError::InvalidOffset);
}

#[test]
fn write_rejects_offset_beyond_size() {
    let (_, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    assert_eq!(fs.write("/f", 1, b"x").unwrap_err(), FsError::InvalidOffset);
    fs.write("/f", 0, b"abc").unwrap();
    assert_eq!(fs.write("/f", 4, b"x").unwrap_err(), FsError::InvalidOffset);
    assert_eq!(fs.stat("/f").unwrap().size, 3);
}

#[test]
fn write_rejects_too_large_and_preserves_content() {
    let (disk, mut fs) = fixture(20);
    fs.create("/f").unwrap();
    let max_data = pattern(MAX_FILE_SIZE, 11);
    assert_eq!(fs.write("/f", 0, &max_data).unwrap(), MAX_FILE_SIZE);
    assert_eq!(fs.stat("/f").unwrap().blocks, MAX_FILE_BLOCKS as u32);
    assert_eq!(
        fs.write("/f", MAX_FILE_SIZE as u32, b"x").unwrap_err(),
        FsError::TooLarge
    );
    assert_eq!(
        fs.write("/f", MAX_FILE_SIZE as u32 - 1, b"xy").unwrap_err(),
        FsError::TooLarge
    );
    assert_eq!(
        fs.write("/f", 0, &vec![0u8; MAX_FILE_SIZE + 1]).unwrap_err(),
        FsError::TooLarge
    );
    let mut out = vec![0u8; MAX_FILE_SIZE];
    assert_eq!(fs.read("/f", 0, &mut out).unwrap(), MAX_FILE_SIZE);
    assert_eq!(out, max_data);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/f").unwrap().size, MAX_FILE_SIZE as u32);
}

#[test]
fn max_file_size_boundary_update() {
    let (disk, mut fs) = fixture(20);
    fs.create("/f").unwrap();
    let data = pattern(MAX_FILE_SIZE, 13);
    fs.write("/f", 0, &data).unwrap();
    assert_eq!(fs.free_blocks(), 20 - 1 - 16);
    assert_eq!(
        fs.write("/f", MAX_FILE_SIZE as u32 - 1, b"Z").unwrap(),
        1
    );
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size, MAX_FILE_SIZE as u32);
    assert_eq!(st.blocks, 16);
    let mut last = [0u8; 1];
    assert_eq!(fs.read("/f", MAX_FILE_SIZE as u32 - 1, &mut last).unwrap(), 1);
    assert_eq!(last, [b'Z']);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/f").unwrap().size, MAX_FILE_SIZE as u32);
}

#[test]
fn read_missing_or_invalid_path() {
    let (_, mut fs) = fixture(8);
    let mut buf = [0u8; 4];
    assert_eq!(fs.read("/missing", 0, &mut buf).unwrap_err(), FsError::NotFound);
    assert_eq!(fs.read("/", 0, &mut buf).unwrap_err(), FsError::InvalidPath);
    assert_eq!(fs.read("bad", 0, &mut buf).unwrap_err(), FsError::InvalidPath);
    assert_eq!(fs.stat("/missing").unwrap_err(), FsError::NotFound);
    assert_eq!(fs.write("/missing", 0, b"x").unwrap_err(), FsError::NotFound);
    assert_eq!(fs.truncate("/missing", 0).unwrap_err(), FsError::NotFound);
    assert_eq!(fs.remove("/missing").unwrap_err(), FsError::NotFound);
}

#[test]
fn persistence_across_remount() {
    let (disk, mut fs) = fixture(24);
    let f1 = b"one".to_vec();
    let f2 = pattern(2 * BLOCK_SIZE + 17, 5);
    put_file(&mut fs, "/a", &f1);
    put_file(&mut fs, "/b", &f2);
    fs.create("/empty").unwrap();
    fs.flush().unwrap();
    let free_before = fs.free_blocks();
    let count_before = fs.file_count();
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    assert_eq!(mounted.free_blocks(), free_before);
    assert_eq!(mounted.file_count(), count_before);
    assert_eq!(mounted.stat("/empty").unwrap().size, 0);
    let mut out1 = [0u8; 4];
    assert_eq!(mounted.read("/a", 0, &mut out1).unwrap(), 3);
    assert_eq!(&out1[..3], b"one");
    let mut out2 = vec![0u8; f2.len()];
    assert_eq!(mounted.read("/b", 0, &mut out2).unwrap(), f2.len());
    assert_eq!(out2, f2);
    assert_accounting(&mounted);
}

#[test]
fn unflushed_changes_not_persisted_until_flush() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"one");
    fs.create("/b").unwrap();
    fs.write("/b", 0, b"two").unwrap();
    assert!(fs.is_dirty());
    {
        let mounted = remount(&disk).unwrap();
        assert!(mounted.stat("/a").is_ok());
        assert_eq!(mounted.stat("/b").unwrap_err(), FsError::NotFound);
    }
    fs.flush().unwrap();
    assert!(!fs.is_dirty());
    let mut mounted = remount(&disk).unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(mounted.read("/b", 0, &mut buf).unwrap(), 3);
    assert_eq!(&buf[..3], b"two");
}

#[test]
fn flush_clears_dirty_and_flushes_device() {
    let (disk, mut fs) = fixture(8);
    let before = disk.borrow().flushes;
    fs.flush().unwrap();
    assert_eq!(disk.borrow().flushes, before + 1);
    assert!(!fs.is_dirty());
    fs.create("/a").unwrap();
    assert!(fs.is_dirty());
    fs.flush().unwrap();
    assert!(!fs.is_dirty());
    assert_eq!(disk.borrow().flushes, before + 2);
}

#[test]
fn truncate_shrinks_and_frees_blocks() {
    let (disk, mut fs) = fixture(8);
    let data = pattern(3 * BLOCK_SIZE, 21);
    fs.create("/f").unwrap();
    fs.write("/f", 0, &data).unwrap();
    assert_eq!(fs.free_blocks(), 4);
    fs.truncate("/f", 100).unwrap();
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size, 100);
    assert_eq!(st.blocks, 1);
    assert_eq!(st.first_block, Some(1));
    assert_eq!(st.checksum, crc32(&data[..100]));
    assert_eq!(fs.free_blocks(), 6);
    let mut out = [0u8; 150];
    assert_eq!(fs.read("/f", 0, &mut out).unwrap(), 100);
    assert_eq!(&out[..100], &data[..100]);
    assert_eq!(fs.read("/f", 100, &mut out).unwrap(), 0);
    assert_eq!(fs.read("/f", 101, &mut out).unwrap_err(), FsError::InvalidOffset);
    assert!(disk.borrow().blocks[1][100..].iter().all(|&b| b == 0));
    fs.flush().unwrap();
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    let mut out = [0u8; 100];
    assert_eq!(mounted.read("/f", 0, &mut out).unwrap(), 100);
    assert_eq!(&out[..], &data[..100]);
    assert_eq!(mounted.free_blocks(), 6);
}

#[test]
fn truncate_to_zero_frees_all_blocks() {
    let (disk, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    fs.write("/f", 0, &pattern(5000, 1)).unwrap();
    assert_eq!(fs.free_blocks(), 5);
    fs.truncate("/f", 0).unwrap();
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size, 0);
    assert_eq!(st.blocks, 0);
    assert_eq!(st.first_block, None);
    assert_eq!(st.checksum, 0);
    assert_eq!(fs.free_blocks(), 7);
    let mut buf = [0u8; 4];
    assert_eq!(fs.read("/f", 0, &mut buf).unwrap(), 0);
    fs.write("/f", 0, b"new").unwrap();
    assert_eq!(fs.stat("/f").unwrap().size, 3);
    assert_eq!(fs.free_blocks(), 6);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/f").unwrap().size, 3);
    assert_eq!(mounted.stat("/f").unwrap().blocks, 1);
}

#[test]
fn truncate_grows_with_zero_fill() {
    let (disk, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    fs.write("/f", 0, b"abc").unwrap();
    fs.truncate("/f", 5000).unwrap();
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size, 5000);
    assert_eq!(st.blocks, 2);
    let checksum = st.checksum;
    assert_eq!(fs.free_blocks(), 5);
    let mut out = vec![0xAAu8; 5000];
    assert_eq!(fs.read("/f", 0, &mut out).unwrap(), 5000);
    assert_eq!(&out[..3], b"abc");
    assert!(out[3..].iter().all(|&b| b == 0));
    assert_eq!(checksum, crc32(&out));
    fs.truncate("/f", (2 * BLOCK_SIZE + 7) as u32).unwrap();
    let grown = (2 * BLOCK_SIZE + 7) as u32;
    let st = fs.stat("/f").unwrap();
    assert_eq!(st.size, grown);
    assert_eq!(st.blocks, 3);
    let mut big = vec![0x55u8; grown as usize];
    assert_eq!(fs.read("/f", 0, &mut big).unwrap(), grown as usize);
    assert_eq!(&big[..3], b"abc");
    assert!(big[3..].iter().all(|&b| b == 0));
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/f").unwrap().size, (2 * BLOCK_SIZE + 7) as u32);
}

#[test]
fn truncate_same_size_is_noop() {
    let (_, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    fs.write("/f", 0, b"abcdef").unwrap();
    fs.flush().unwrap();
    fs.truncate("/f", 6).unwrap();
    assert!(!fs.is_dirty());
    let mut out = [0u8; 6];
    assert_eq!(fs.read("/f", 0, &mut out).unwrap(), 6);
    assert_eq!(&out, b"abcdef");
}

#[test]
fn truncate_rejects_too_large() {
    let (_, mut fs) = fixture(8);
    fs.create("/f").unwrap();
    fs.write("/f", 0, b"abc").unwrap();
    assert_eq!(
        fs.truncate("/f", MAX_FILE_SIZE as u32 + 1).unwrap_err(),
        FsError::TooLarge
    );
    assert_eq!(fs.stat("/f").unwrap().size, 3);
}

#[test]
fn truncate_grow_relocates_when_in_place_blocked() {
    let (disk, mut fs) = fixture(5);
    fs.create("/a").unwrap();
    fs.write("/a", 0, b"A").unwrap();
    fs.create("/b").unwrap();
    fs.write("/b", 0, b"B").unwrap();
    assert_eq!(fs.free_blocks(), 2);
    // /a is at block 1, /b at block 2; growing /a to 2 blocks cannot extend
    // in place, so it must move to the free run at blocks 3..4.
    fs.truncate("/a", 5000).unwrap();
    let a = fs.stat("/a").unwrap();
    let b = fs.stat("/b").unwrap();
    assert_eq!(a.first_block, Some(3));
    assert_eq!(a.blocks, 2);
    assert_eq!(b.first_block, Some(2));
    assert_eq!(fs.free_blocks(), 1);
    let mut out = vec![1u8; 5000];
    assert_eq!(fs.read("/a", 0, &mut out).unwrap(), 5000);
    assert_eq!(out[0], b'A');
    assert!(out[1..].iter().all(|&x| x == 0));
    let mut bb = [0u8; 1];
    assert_eq!(fs.read("/b", 0, &mut bb).unwrap(), 1);
    assert_eq!(bb, [b'B']);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/a").unwrap().first_block, Some(3));
    assert_eq!(mounted.free_blocks(), 1);
}

#[test]
fn remove_frees_blocks_and_notfound() {
    let (_, mut fs) = fixture(8);
    fs.create("/a").unwrap();
    fs.write("/a", 0, &pattern(5000, 2)).unwrap();
    fs.create("/b").unwrap();
    assert_eq!(fs.free_blocks(), 5);
    fs.remove("/a").unwrap();
    assert_eq!(fs.free_blocks(), 7);
    assert_eq!(fs.file_count(), 1);
    assert_eq!(fs.stat("/a").unwrap_err(), FsError::NotFound);
    assert_eq!(fs.remove("/a").unwrap_err(), FsError::NotFound);
    assert_eq!(fs.remove("relative").unwrap_err(), FsError::InvalidPath);
    assert_eq!(fs.stat("/b").unwrap().size, 0);
}

#[test]
fn remove_then_reuse_blocks() {
    let (disk, mut fs) = fixture(4);
    fs.create("/a").unwrap();
    fs.write("/a", 0, &pattern(2 * BLOCK_SIZE, 1)).unwrap();
    fs.create("/b").unwrap();
    fs.write("/b", 0, b"b").unwrap();
    assert_eq!(fs.free_blocks(), 0);
    fs.create("/c").unwrap();
    assert_eq!(fs.write("/c", 0, b"c").unwrap_err(), FsError::NoSpace);
    fs.remove("/a").unwrap();
    assert_eq!(fs.free_blocks(), 2);
    let cdata = pattern(2 * BLOCK_SIZE, 9);
    assert_eq!(fs.write("/c", 0, &cdata).unwrap(), cdata.len());
    assert_eq!(fs.free_blocks(), 0);
    let c = fs.stat("/c").unwrap();
    assert_eq!(c.first_block, Some(1));
    assert_eq!(c.blocks, 2);
    let mut out = vec![0u8; cdata.len()];
    assert_eq!(fs.read("/c", 0, &mut out).unwrap(), cdata.len());
    assert_eq!(out, cdata);
    let mut b = [0u8; 1];
    assert_eq!(fs.read("/b", 0, &mut b).unwrap(), 1);
    assert_eq!(b, [b'b']);
    fs.flush().unwrap();
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    let mut out = vec![0u8; cdata.len()];
    assert_eq!(mounted.read("/c", 0, &mut out).unwrap(), cdata.len());
    assert_eq!(out, cdata);
    assert_accounting(&mounted);
}

#[test]
fn full_disk_write_returns_no_space_and_preserves_file() {
    let (_, mut fs) = fixture(3);
    fs.create("/a").unwrap();
    let block = pattern(BLOCK_SIZE, 4);
    fs.write("/a", 0, &block).unwrap();
    assert_eq!(fs.free_blocks(), 1);
    fs.truncate("/a", (BLOCK_SIZE + 1) as u32).unwrap();
    assert_eq!(fs.free_blocks(), 0);
    assert_eq!(
        fs.write("/a", (BLOCK_SIZE + 1) as u32, &pattern(BLOCK_SIZE, 5))
            .unwrap_err(),
        FsError::NoSpace
    );
    let st = fs.stat("/a").unwrap();
    assert_eq!(st.size, (BLOCK_SIZE + 1) as u32);
    assert_eq!(st.blocks, 2);
    let mut out = vec![0u8; BLOCK_SIZE + 1];
    assert_eq!(fs.read("/a", 0, &mut out).unwrap(), BLOCK_SIZE + 1);
    assert_eq!(&out[..BLOCK_SIZE], &block[..]);
    assert_eq!(out[BLOCK_SIZE], 0);
    // Empty file creation is still allowed even when data blocks are full.
    fs.create("/b").unwrap();
    assert_eq!(fs.write("/b", 0, b"x").unwrap_err(), FsError::NoSpace);
    assert_eq!(fs.stat("/b").unwrap().size, 0);
    assert_eq!(fs.stat("/b").unwrap().blocks, 0);
}

#[test]
fn full_disk_truncate_grow_returns_no_space() {
    let (_, mut fs) = fixture(2);
    fs.create("/a").unwrap();
    let data = pattern(BLOCK_SIZE, 4);
    fs.write("/a", 0, &data).unwrap();
    assert_eq!(fs.free_blocks(), 0);
    assert_eq!(
        fs.truncate("/a", (2 * BLOCK_SIZE) as u32).unwrap_err(),
        FsError::NoSpace
    );
    let st = fs.stat("/a").unwrap();
    assert_eq!(st.size, BLOCK_SIZE as u32);
    assert_eq!(st.blocks, 1);
    assert_eq!(st.checksum, crc32(&data));
    let mut out = vec![0u8; BLOCK_SIZE];
    assert_eq!(fs.read("/a", 0, &mut out).unwrap(), BLOCK_SIZE);
    assert_eq!(out, data);
}

#[test]
fn full_disk_relocation_returns_no_space() {
    let (_, mut fs) = fixture(6);
    fs.create("/a").unwrap();
    fs.write("/a", 0, b"A").unwrap();
    fs.create("/b").unwrap();
    fs.write("/b", 0, &pattern(2 * BLOCK_SIZE, 1)).unwrap();
    fs.create("/c").unwrap();
    fs.write("/c", 0, b"C").unwrap();
    assert_eq!(fs.free_blocks(), 1);
    assert_eq!(
        fs.write("/a", 1, &pattern(BLOCK_SIZE, 2)).unwrap_err(),
        FsError::NoSpace
    );
    let st = fs.stat("/a").unwrap();
    assert_eq!(st.size, 1);
    assert_eq!(st.blocks, 1);
    let mut out = [0u8; 2];
    assert_eq!(fs.read("/a", 0, &mut out).unwrap(), 1);
    assert_eq!(out[0], b'A');
    assert_accounting(&fs);
}

#[test]
fn relocation_when_in_place_growth_blocked() {
    let (disk, mut fs) = fixture(5);
    fs.create("/a").unwrap();
    fs.write("/a", 0, b"alpha").unwrap();
    fs.create("/b").unwrap();
    fs.write("/b", 0, b"beta").unwrap();
    assert_eq!(fs.free_blocks(), 2);
    let growth = pattern(5000, 33);
    assert_eq!(fs.write("/a", 5, &growth).unwrap(), growth.len());
    let a = fs.stat("/a").unwrap();
    let b = fs.stat("/b").unwrap();
    assert_eq!(a.size, 5005);
    assert_eq!(a.first_block, Some(3));
    assert_eq!(a.blocks, 2);
    assert_eq!(b.first_block, Some(2));
    assert_eq!(fs.free_blocks(), 1);
    let mut out = vec![0u8; 5005];
    assert_eq!(fs.read("/a", 0, &mut out).unwrap(), 5005);
    assert_eq!(&out[..5], b"alpha");
    assert_eq!(&out[5..], &growth[..]);
    let mut bb = [0u8; 4];
    assert_eq!(fs.read("/b", 0, &mut bb).unwrap(), 4);
    assert_eq!(&bb, b"beta");
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/a").unwrap().first_block, Some(3));
    assert_eq!(mounted.stat("/b").unwrap().first_block, Some(2));
    assert_accounting(&mounted);
}

#[test]
fn free_block_accounting_stays_consistent_across_operations() {
    let (disk, mut fs) = fixture(16);
    assert_accounting(&fs);
    fs.create("/a").unwrap();
    fs.write("/a", 0, &pattern(9000, 1)).unwrap();
    assert_accounting(&fs);
    fs.create("/b").unwrap();
    fs.write("/b", 0, &pattern(100, 2)).unwrap();
    assert_accounting(&fs);
    fs.write("/a", 4000, &pattern(3000, 3)).unwrap();
    assert_accounting(&fs);
    fs.truncate("/a", 100).unwrap();
    assert_accounting(&fs);
    fs.truncate("/b", 8000).unwrap();
    assert_accounting(&fs);
    fs.remove("/a").unwrap();
    assert_accounting(&fs);
    fs.truncate("/b", 0).unwrap();
    assert_accounting(&fs);
    assert_eq!(fs.free_blocks(), 15);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_accounting(&mounted);
    assert_eq!(mounted.free_blocks(), 15);
    assert_eq!(mounted.file_count(), 1);
}

#[test]
fn list_returns_all_files_in_slot_order() {
    let (disk, mut fs) = fixture(12);
    fs.create("/z").unwrap();
    fs.create("/a").unwrap();
    fs.create("/m").unwrap();
    fs.write("/z", 0, b"zz").unwrap();
    fs.write("/m", 0, b"mmm").unwrap();
    fs.remove("/a").unwrap();
    fs.create("/b").unwrap();
    fs.write("/b", 0, b"b").unwrap();
    let listed: Vec<(String, u32)> = fs
        .list()
        .map(|s| (s.path.to_string(), s.size))
        .collect();
    assert_eq!(
        listed,
        vec![
            ("/z".to_string(), 2),
            ("/b".to_string(), 1),
            ("/m".to_string(), 3),
        ]
    );
    assert_eq!(fs.file_count(), 3);
    fs.flush().unwrap();
    drop(fs);
    let mounted = remount(&disk).unwrap();
    let paths: Vec<String> = mounted.list().map(|s| s.path.to_string()).collect();
    assert_eq!(paths, vec!["/z", "/b", "/m"]);
}

#[test]
fn two_files_are_isolated() {
    let (disk, mut fs) = fixture(16);
    let a = pattern(5000, 10);
    let b = pattern(5000, 200);
    fs.create("/a").unwrap();
    fs.write("/a", 0, &a).unwrap();
    fs.create("/b").unwrap();
    fs.write("/b", 0, &b).unwrap();
    let mut oa = vec![0u8; a.len()];
    let mut ob = vec![0u8; b.len()];
    assert_eq!(fs.read("/a", 0, &mut oa).unwrap(), a.len());
    assert_eq!(fs.read("/b", 0, &mut ob).unwrap(), b.len());
    assert_eq!(oa, a);
    assert_eq!(ob, b);
    assert_eq!(fs.stat("/a").unwrap().checksum, crc32(&a));
    assert_eq!(fs.stat("/b").unwrap().checksum, crc32(&b));
    fs.remove("/a").unwrap();
    let mut ob2 = vec![0u8; b.len()];
    assert_eq!(fs.read("/b", 0, &mut ob2).unwrap(), b.len());
    assert_eq!(ob2, b);
    assert_eq!(fs.stat("/a").unwrap_err(), FsError::NotFound);
    fs.flush().unwrap();
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    let mut ob3 = vec![0u8; b.len()];
    assert_eq!(mounted.read("/b", 0, &mut ob3).unwrap(), b.len());
    assert_eq!(ob3, b);
}

#[test]
fn runtime_read_detects_corrupt_data() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"hello");
    disk.borrow_mut().blocks[1][0] ^= 0x01;
    let mut buf = [0u8; 8];
    assert_eq!(
        fs.read("/a", 0, &mut buf).unwrap_err(),
        FsError::CorruptData
    );
}

#[test]
fn device_read_error_propagates() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"data");
    disk.borrow_mut().fail_read = true;
    let mut buf = [0u8; 8];
    assert_eq!(
        fs.read("/a", 0, &mut buf).unwrap_err(),
        FsError::Device(DeviceError::Io)
    );
    assert_eq!(fs.stat("/a").unwrap().size, 4);
    assert_eq!(
        remount(&disk).unwrap_err(),
        FsError::Device(DeviceError::Io)
    );
    disk.borrow_mut().fail_read = false;
    assert_eq!(fs.read("/a", 0, &mut buf).unwrap(), 4);
    assert_eq!(&buf[..4], b"data");
}

#[test]
fn failed_write_keeps_metadata_and_retry_succeeds() {
    let (disk, mut fs) = fixture(8);
    put_file(&mut fs, "/a", b"hello");
    fs.create("/b").unwrap();
    fs.flush().unwrap();
    disk.borrow_mut().fail_write = true;
    assert_eq!(
        fs.write("/b", 0, b"world").unwrap_err(),
        FsError::Device(DeviceError::Io)
    );
    let st = fs.stat("/b").unwrap();
    assert_eq!(st.size, 0);
    assert_eq!(st.blocks, 0);
    assert_eq!(fs.free_blocks(), 6);

    assert_eq!(
        fs.write("/a", 0, b"X").unwrap_err(),
        FsError::Device(DeviceError::Io)
    );
    let a = fs.stat("/a").unwrap();
    assert_eq!(a.size, 5);
    let mut buf = [0u8; 8];
    assert_eq!(fs.read("/a", 0, &mut buf).unwrap(), 5);
    assert_eq!(&buf[..5], b"hello");

    fs.create("/c").unwrap();
    assert!(fs.is_dirty());
    assert_eq!(fs.flush().unwrap_err(), FsError::Device(DeviceError::Io));
    assert!(fs.is_dirty());

    disk.borrow_mut().fail_write = false;
    assert_eq!(fs.write("/b", 0, b"world").unwrap(), 5);
    fs.flush().unwrap();
    assert!(!fs.is_dirty());
    drop(fs);
    let mut mounted = remount(&disk).unwrap();
    let mut out = [0u8; 8];
    assert_eq!(mounted.read("/b", 0, &mut out).unwrap(), 5);
    assert_eq!(&out[..5], b"world");
    assert_eq!(mounted.read("/a", 0, &mut out).unwrap(), 5);
    assert_eq!(&out[..5], b"hello");
    assert_accounting(&mounted);
}

#[test]
fn failed_flush_keeps_dirty_and_retry_succeeds() {
    let (disk, mut fs) = fixture(8);
    fs.create("/a").unwrap();
    fs.write("/a", 0, b"x").unwrap();
    disk.borrow_mut().fail_flush = true;
    assert_eq!(fs.flush().unwrap_err(), FsError::Device(DeviceError::Io));
    assert!(fs.is_dirty());
    disk.borrow_mut().fail_flush = false;
    fs.flush().unwrap();
    assert!(!fs.is_dirty());
    drop(fs);
    let mounted = remount(&disk).unwrap();
    assert_eq!(mounted.stat("/a").unwrap().size, 1);
}

#[test]
fn device_bounds_and_buffer_checks() {
    let disk = disk_with(2);
    let mut dev = device(&disk);
    let mut block = [0u8; BLOCK_SIZE];
    assert_eq!(
        dev.read_block(2, &mut block),
        Err(DeviceError::OutOfBounds)
    );
    assert_eq!(
        dev.read_block(u32::MAX, &mut block),
        Err(DeviceError::OutOfBounds)
    );
    let payload = [0xABu8; BLOCK_SIZE];
    assert_eq!(dev.write_block(2, &payload), Err(DeviceError::OutOfBounds));
    assert_eq!(
        dev.read_block(0, &mut [0u8; 8]),
        Err(DeviceError::InvalidBuffer)
    );
    assert_eq!(
        dev.write_block(0, &[0u8; 8]),
        Err(DeviceError::InvalidBuffer)
    );
    assert!(dev.read_block(0, &mut block).is_ok());
    assert_eq!(block, [0u8; BLOCK_SIZE]);
    assert!(dev.write_block(1, &payload).is_ok());
    block.fill(0);
    assert!(dev.read_block(1, &mut block).is_ok());
    assert_eq!(block, payload);
    assert!(dev.flush().is_ok());
}

#[test]
fn superblock_and_entry_layout_is_little_endian() {
    let (disk, mut fs) = fixture(8);
    fs.create("/a").unwrap();
    fs.write("/a", 0, b"A").unwrap();
    fs.flush().unwrap();
    let d = disk.borrow();
    let sb = &d.blocks[0];
    assert_eq!(&sb[0..8], b"ALPXPFS1");
    assert_eq!(&sb[8..12], &[1, 0, 0, 0]);
    assert_eq!(&sb[12..16], &[0x00, 0x10, 0x00, 0x00]);
    assert_eq!(&sb[16..20], &[8, 0, 0, 0]);
    assert_eq!(&sb[20..24], &[8, 0, 0, 0]);
    assert_eq!(&sb[24..28], &[96, 0, 0, 0]);
    assert_eq!(&sb[28..32], &[1, 0, 0, 0]);
    assert_eq!(&sb[32..36], &[6, 0, 0, 0]);
    assert_eq!(&sb[36..40], &[0, 0, 0, 0]);
    let entry = &sb[TABLE_OFFSET..TABLE_OFFSET + ENTRY_SIZE];
    assert_eq!(&entry[0..4], &[1, 0, 0, 0]);
    assert_eq!(&entry[4..8], &[2, 0, 0, 0]);
    assert_eq!(&entry[8..12], &[1, 0, 0, 0]);
    assert_eq!(&entry[12..16], &[1, 0, 0, 0]);
    assert_eq!(&entry[16..20], &[1, 0, 0, 0]);
    assert_eq!(&entry[20..24], &crc32(b"A").to_le_bytes());
    assert_eq!(&entry[24..32], &[0u8; 8]);
    assert_eq!(&entry[32..34], b"/a");
    assert!(entry[34..80].iter().all(|&b| b == 0));
    assert!(entry[80..96].iter().all(|&b| b == 0));
    let second = &sb[TABLE_OFFSET + ENTRY_SIZE..TABLE_OFFSET + 2 * ENTRY_SIZE];
    assert!(second.iter().all(|&b| b == 0));
    assert_eq!(&d.blocks[1][..1], b"A");
    assert!(d.blocks[1][1..].iter().all(|&b| b == 0));
}
