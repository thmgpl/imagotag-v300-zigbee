//! Klucze sieci Zigbee w ostatnich 16 KB pamieci procesora (dwie strony po
//! 8 KB). Na podstawie `products/efr32mg22-sensor` z zigbee-rs.

use efr32s2_hal::flash::{Efr32s2Flash, FLASH_PAGE_SIZE, FlashError};
use embedded_storage::nor_flash::{ErrorType, NorFlash, ReadNorFlash};
use zigbee_runtime::security_journal::SecurityStateJournal;
use zigbee_runtime::security_store::{SecurityStateStore, SecurityStoreError};

/// Musi sie zgadzac z obszarem PERSISTENCE w `link/memory.x`.
const PARTITION_START: u32 = 0x0003_C000;
const SECTOR_SIZE: usize = 8 * 1024;
const PARTITION_SIZE: usize = 2 * SECTOR_SIZE;

const _: () = assert!(SECTOR_SIZE == FLASH_PAGE_SIZE);
const _: () = assert!(PARTITION_START as usize + PARTITION_SIZE == 256 * 1024);

/// Ogranicza zapis i kasowanie do obszaru kluczy.
pub struct PartitionFlash(Efr32s2Flash);

fn physical(offset: u32, length: usize) -> Result<u32, FlashError> {
    (offset as usize)
        .checked_add(length)
        .filter(|end| *end <= PARTITION_SIZE)
        .map(|_| PARTITION_START + offset)
        .ok_or(FlashError::OutOfBounds)
}

impl ErrorType for PartitionFlash {
    type Error = FlashError;
}

impl ReadNorFlash for PartitionFlash {
    const READ_SIZE: usize = Efr32s2Flash::READ_SIZE;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), FlashError> {
        self.0.read(physical(offset, bytes.len())?, bytes)
    }

    fn capacity(&self) -> usize {
        PARTITION_SIZE
    }
}

impl NorFlash for PartitionFlash {
    const WRITE_SIZE: usize = Efr32s2Flash::WRITE_SIZE;
    const ERASE_SIZE: usize = Efr32s2Flash::ERASE_SIZE;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), FlashError> {
        let length = to.checked_sub(from).ok_or(FlashError::OutOfBounds)?;
        let start = physical(from, length as usize)?;
        self.0.erase(start, start + length)
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), FlashError> {
        self.0.write(physical(offset, bytes.len())?, bytes)
    }
}

pub type SecurityStore = SecurityStateJournal<PartitionFlash, SECTOR_SIZE>;

/// Otworz dziennik kluczy. Gdy nie ma w nim poprawnego wpisu, obie strony
/// sa kasowane, zeby przypadkowe bajty nie zostaly uznane za klucze.
pub fn open(flash: Efr32s2Flash) -> Result<SecurityStore, SecurityStoreError> {
    let mut store =
        SecurityStore::new_with_sector_size(PartitionFlash(flash), 0, SECTOR_SIZE as u32);
    if store.load()?.is_none() {
        store
            .storage_mut()
            .erase(0, PARTITION_SIZE as u32)
            .map_err(|_| SecurityStoreError::Hardware)?;
    }
    Ok(store)
}
