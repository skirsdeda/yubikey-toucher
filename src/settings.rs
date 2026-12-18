use core::fmt;

use embassy_embedded_hal::adapter::BlockingAsync;
use esp_bootloader_esp_idf::partitions::{
    Error as PartitionError, FlashRegion, PARTITION_TABLE_MAX_LEN, read_partition_table,
};
use esp_storage::FlashStorage;
use log::{info, warn};
use sequential_storage::{
    cache::{Cache, Uncached},
    map::{MapConfig, MapConfigError, MapStorage},
};

const SCHEMA_VERSION: u32 = 1;
const INVALID_MARKER: u32 = 0;
const VALID_MARKER: u32 = 0x5449_4d45;
const KEY_SCHEMA: u8 = 0;
const KEY_DOWN_MS: u8 = 1;
const KEY_TOUCH_MS: u8 = 2;
const KEY_UP_MS: u8 = 3;
const KEY_VALID: u8 = 4;

pub const MIN_TIMING_MS: u64 = 10;
pub const MAX_TIMING_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timings {
    pub down_ms: u64,
    pub touch_ms: u64,
    pub up_ms: u64,
}

impl Timings {
    pub fn is_valid(self) -> bool {
        self.up_ms > self.down_ms
            && [self.down_ms, self.touch_ms, self.up_ms]
                .into_iter()
                .all(|value| (MIN_TIMING_MS..=MAX_TIMING_MS).contains(&value))
    }
}

pub enum InitError {
    Partition(PartitionError),
    MissingSettingsPartition,
    InvalidMap(MapConfigError),
}

impl fmt::Debug for InitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Partition(err) => formatter.debug_tuple("Partition").field(err).finish(),
            Self::MissingSettingsPartition => formatter.write_str("MissingSettingsPartition"),
            Self::InvalidMap(err) => formatter.debug_tuple("InvalidMap").field(err).finish(),
        }
    }
}

type Region<'a, 'd> = FlashRegion<'a, FlashStorage<'d>>;
type AsyncRegion<'a, 'd> = BlockingAsync<Region<'a, 'd>>;
type SettingsCache = Cache<Uncached, Uncached, Uncached, u8>;
type SettingsMap<'a, 'd> = MapStorage<u8, AsyncRegion<'a, 'd>, SettingsCache>;
type StorageError = sequential_storage::Error<PartitionError>;

pub struct SettingsStorage<'a, 'd> {
    map: SettingsMap<'a, 'd>,
    buffer: [u8; 16],
}

impl<'a, 'd> SettingsStorage<'a, 'd> {
    pub fn new(
        flash: &'a mut FlashStorage<'d>,
        partition_table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Result<Self, InitError> {
        let table =
            read_partition_table(flash, partition_table_buffer).map_err(InitError::Partition)?;
        let partition = table
            .iter()
            .find(|entry| entry.label_as_str() == "settings")
            .ok_or(InitError::MissingSettingsPartition)?;
        let region = partition.as_embedded_storage(flash);
        // FlashRegion 0.4 rejects an erase whose end equals the partition size.
        let range = 0..region.partition_size() as u32 - FlashStorage::SECTOR_SIZE;
        let config = MapConfig::try_new(range).map_err(InitError::InvalidMap)?;
        let map = MapStorage::new(BlockingAsync::new(region), config, Cache::new_uncached());

        Ok(Self {
            map,
            buffer: [0; 16],
        })
    }

    pub async fn load(&mut self) -> Option<Timings> {
        match self.load_inner().await {
            Ok(Some(timings)) if timings.is_valid() => {
                info!("Loaded persisted timings: {:?}", timings);
                Some(timings)
            }
            Ok(_) => {
                info!("No complete, valid persisted timings");
                None
            }
            Err(err) => {
                warn!("Failed to load timings: {:?}", err);
                None
            }
        }
    }

    async fn load_inner(&mut self) -> Result<Option<Timings>, StorageError> {
        let Some(schema) = self.fetch(KEY_SCHEMA).await? else {
            return Ok(None);
        };
        let Some(valid) = self.fetch(KEY_VALID).await? else {
            return Ok(None);
        };
        if schema != SCHEMA_VERSION || valid != VALID_MARKER {
            return Ok(None);
        }

        let Some(down_ms) = self.fetch(KEY_DOWN_MS).await? else {
            return Ok(None);
        };
        let Some(touch_ms) = self.fetch(KEY_TOUCH_MS).await? else {
            return Ok(None);
        };
        let Some(up_ms) = self.fetch(KEY_UP_MS).await? else {
            return Ok(None);
        };

        Ok(Some(Timings {
            down_ms: down_ms as u64,
            touch_ms: touch_ms as u64,
            up_ms: up_ms as u64,
        }))
    }

    pub async fn save(&mut self, timings: Timings) -> bool {
        if !timings.is_valid() {
            warn!("Refusing to save invalid timings: {:?}", timings);
            return false;
        }

        match self.save_inner(timings).await {
            Ok(()) => {
                info!("Saved timings: {:?}", timings);
                true
            }
            Err(err) => {
                warn!("Failed to save timings: {:?}", err);
                false
            }
        }
    }

    async fn save_inner(&mut self, timings: Timings) -> Result<(), StorageError> {
        self.store(KEY_VALID, INVALID_MARKER).await?;
        self.store(KEY_SCHEMA, SCHEMA_VERSION).await?;
        self.store(KEY_DOWN_MS, timings.down_ms as u32).await?;
        self.store(KEY_TOUCH_MS, timings.touch_ms as u32).await?;
        self.store(KEY_UP_MS, timings.up_ms as u32).await?;
        self.store(KEY_VALID, VALID_MARKER).await
    }

    async fn fetch(&mut self, key: u8) -> Result<Option<u32>, StorageError> {
        self.map.fetch_item(&mut self.buffer, &key).await
    }

    async fn store(&mut self, key: u8, value: u32) -> Result<(), StorageError> {
        self.map.store_item(&mut self.buffer, &key, &value).await
    }
}
