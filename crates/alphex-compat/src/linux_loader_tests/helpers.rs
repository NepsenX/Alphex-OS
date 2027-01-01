use super::super::*;

pub const RX: u32 = 5;
pub const RW: u32 = 6;
pub const R: u32 = 4;

#[derive(Clone, Copy)]
pub struct Phdr {
    pub p_type: u32,
    pub flags: u32,
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
}

pub fn load(flags: u32, offset: u64, vaddr: u64, filesz: u64, memsz: u64) -> Phdr {
    Phdr {
        p_type: PT_LOAD,
        flags,
        offset,
        vaddr,
        filesz,
        memsz,
    }
}

pub fn build_elf_with(entry: u64, phdrs: &[Phdr], min_file_len: usize) -> Vec<u8> {
    let table_end = ELF64_HEADER_SIZE + phdrs.len() * ELF64_PHDR_SIZE;
    let mut file_end = table_end;
    for p in phdrs {
        if let Some(end) = p.offset.checked_add(p.filesz) {
            if let Ok(end_usize) = usize::try_from(end) {
                if end_usize > file_end {
                    file_end = end_usize;
                }
            }
        }
    }
    let len = file_end.max(min_file_len);
    let mut bytes = vec![0u8; len];
    bytes[0..4].copy_from_slice(&ELF_MAGIC);
    bytes[4] = ELFCLASS64;
    bytes[5] = ELFDATA2LSB;
    bytes[6] = 1;
    patch_u16(&mut bytes, E_TYPE_OFFSET, ET_EXEC);
    patch_u16(&mut bytes, E_MACHINE_OFFSET, EM_X86_64);
    patch_u32(&mut bytes, E_VERSION_OFFSET, 1);
    patch_u64(&mut bytes, E_ENTRY_OFFSET, entry);
    patch_u64(&mut bytes, E_PHOFF_OFFSET, ELF64_HEADER_SIZE as u64);
    patch_u16(&mut bytes, 52, ELF64_HEADER_SIZE as u16);
    patch_u16(&mut bytes, E_PHENTSIZE_OFFSET, ELF64_PHDR_SIZE as u16);
    patch_u16(&mut bytes, E_PHNUM_OFFSET, phdrs.len() as u16);

    for (index, p) in phdrs.iter().enumerate() {
        let base = ELF64_HEADER_SIZE + index * ELF64_PHDR_SIZE;
        patch_u32(&mut bytes, base, p.p_type);
        patch_u32(&mut bytes, base + 4, p.flags);
        patch_u64(&mut bytes, base + 8, p.offset);
        patch_u64(&mut bytes, base + 16, p.vaddr);
        patch_u64(&mut bytes, base + 24, 0);
        patch_u64(&mut bytes, base + 32, p.filesz);
        patch_u64(&mut bytes, base + 40, p.memsz);
        patch_u64(&mut bytes, base + 48, PAGE_SIZE);
    }
    for p in phdrs {
        if p.p_type == PT_LOAD && p.vaddr >= 0x40_0000 && p.vaddr < 0x40_2000 {
            if let (Ok(start), Ok(size)) = (usize::try_from(p.offset), usize::try_from(p.filesz)) {
                let fill_start = start.max(table_end);
                let fill_end = start.saturating_add(size);
                if fill_start < fill_end {
                    if let Some(slice) = bytes.get_mut(fill_start..fill_end) {
                        for (i, byte) in slice.iter_mut().enumerate() {
                            *byte = 0x90_u8.wrapping_add(i as u8);
                        }
                    }
                }
            }
        }
    }
    bytes
}

pub fn build_elf(entry: u64, phdrs: &[Phdr]) -> Vec<u8> {
    build_elf_with(entry, phdrs, 0)
}

pub fn valid_phdrs() -> Vec<Phdr> {
    vec![
        load(RX, 0x1000, 0x40_0000, 0x200, 0x300),
        load(RW, 0x2000, 0x40_1000, 0x100, 0x2000),
    ]
}

pub fn valid_image() -> Vec<u8> {
    build_elf(0x40_0000, &valid_phdrs())
}

pub fn single_rx() -> Vec<u8> {
    build_elf(0x40_0000, &[load(RX, 0x1000, 0x40_0000, 0x100, 0x100)])
}

pub fn patch_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

pub fn patch_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn patch_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn cstr_at(stack: &InitialStack, addr: u64) -> Option<Vec<u8>> {
    let offset = usize::try_from(addr.checked_sub(stack.region_base)?).ok()?;
    let slice = stack.image.get(offset..)?;
    let end = slice.iter().position(|&b| b == 0)?;
    Some(slice[..end].to_vec())
}

pub const PH0: usize = ELF64_HEADER_SIZE;
