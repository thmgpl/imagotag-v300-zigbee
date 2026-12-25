//! Klaster Zigbee 0xFC00 etykiety.
//!
//! Numery komend i atrybutow sa takie jak w ZBee437 tam, gdzie znacza to
//! samo. Ekran klimatu (format 3) etykieta rysuje sama z przyslanych liczb.
//! Uklady tekstowe rysuje konwerter Zigbee2MQTT i wysyla jako obraz, wiec nie
//! ma atrybutow line1..line4.

use zigbee_zcl::attribute::{AttributeAccess, AttributeDefinition, AttributeStore};
use zigbee_zcl::clusters::{AttributeStoreAccess, AttributeStoreMutAccess, Cluster};
use zigbee_zcl::data_types::{ZclDataType, ZclValue};
use zigbee_zcl::{AttributeId, ClusterId, CommandId, ZclStatus};

use crate::epd::Colors;
use crate::store::{ImageStore, Nor, StoreError};

pub const CLUSTER_ID: ClusterId = ClusterId(0xFC00);

pub const ATTR_PANEL_TIMEOUTS: AttributeId = AttributeId(0x0005);
/// Temperatura procesora, stopnie C w formacie 8.8 ze znakiem.
pub const ATTR_PANEL_TEMP: AttributeId = AttributeId(0x0007);
pub const ATTR_REFRESH_SEQ: AttributeId = AttributeId(0x000B);
pub const ATTR_PANEL_STATUS: AttributeId = AttributeId(0x000C);
/// 0 nieznany, 1 bialo-czarny, 2 bialo-czarno-czerwony.
pub const ATTR_PANEL_COLORS: AttributeId = AttributeId(0x0010);
/// CRC-32 obrazu, ktory jest na ekranie (0 = zaden).
pub const ATTR_SHOWN_CRC: AttributeId = AttributeId(0x0011);
/// Licznik zblizen telefonu z NFC.
pub const ATTR_TAP_COUNT: AttributeId = AttributeId(0x0012);
/// Napis typu panelu z jego pamieci OTP.
pub const ATTR_PANEL_TYPE: AttributeId = AttributeId(0x0013);
/// Napiecie baterii w mV; standardowy klaster podaje je tylko co 100 mV.
pub const ATTR_BATTERY_MV: AttributeId = AttributeId(0x0014);

pub const CMD_IMG_BEGIN: u8 = 0x10;
pub const CMD_IMG_DATA: u8 = 0x11;
/// Opcjonalny bajt: 0 = tylko zapisz, 1 = zapisz i narysuj. Brak = zapisz.
pub const CMD_IMG_END: u8 = 0x12;
pub const CMD_IMG_ABORT: u8 = 0x13;
/// Narysuj zapisany obraz (takze ponownie).
pub const CMD_IMG_SHOW: u8 = 0x14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PanelStatus {
    Ok = 0,
    Refreshing = 1,
    LowBatterySkip = 2,
    BusyTimeout = 3,
    ImageError = 6,
    PanelUnknown = 7,
}

pub struct PanelCluster<F: Nor> {
    attributes: AttributeStore<9>,
    pub images: ImageStore<F>,
    show: bool,
    activity: bool,
    /// Dlugosc i CRC ostatnio przyjetego obrazu, dla powtorzonego `imgEnd`.
    accepted: Option<u32>,
}

impl<F: Nor> PanelCluster<F> {
    pub fn new(images: ImageStore<F>) -> Self {
        let mut attributes = AttributeStore::new();
        let mut add = |id, data_type, access, name, value| {
            let _ = attributes.register(AttributeDefinition { id, data_type, access, name }, value);
        };
        use AttributeAccess::{ReadOnly, Reportable};
        add(ATTR_PANEL_TIMEOUTS, ZclDataType::U8, ReadOnly, "", ZclValue::U8(0));
        add(ATTR_PANEL_TEMP, ZclDataType::U16, ReadOnly, "", ZclValue::U16(0));
        add(ATTR_REFRESH_SEQ, ZclDataType::U16, Reportable, "", ZclValue::U16(0));
        add(ATTR_PANEL_STATUS, ZclDataType::U8, Reportable, "", ZclValue::U8(0));
        add(ATTR_PANEL_COLORS, ZclDataType::U8, ReadOnly, "", ZclValue::U8(0));
        add(ATTR_SHOWN_CRC, ZclDataType::U32, Reportable, "", ZclValue::U32(0));
        add(ATTR_TAP_COUNT, ZclDataType::U16, Reportable, "", ZclValue::U16(0));
        add(
            ATTR_PANEL_TYPE,
            ZclDataType::CharString,
            ReadOnly,
            "",
            ZclValue::CharString(heapless::Vec::new()),
        );
        add(ATTR_BATTERY_MV, ZclDataType::U16, Reportable, "", ZclValue::U16(0));
        Self {
            attributes,
            images,
            show: false,
            activity: false,
            accepted: None,
        }
    }

    fn set(&mut self, id: AttributeId, value: ZclValue) {
        let _ = self.attributes.set_raw(id, value);
    }

    fn get_u16(&self, id: AttributeId) -> u16 {
        match self.attributes.get(id) {
            Some(ZclValue::U16(value)) => *value,
            _ => 0,
        }
    }

    pub fn set_status(&mut self, status: PanelStatus) {
        self.set(ATTR_PANEL_STATUS, ZclValue::U8(status as u8));
    }

    pub fn note_busy_timeout(&mut self) {
        let count = match self.attributes.get(ATTR_PANEL_TIMEOUTS) {
            Some(ZclValue::U8(count)) => count.saturating_add(1),
            _ => 1,
        };
        self.set(ATTR_PANEL_TIMEOUTS, ZclValue::U8(count));
        self.set_status(PanelStatus::BusyTimeout);
    }

    /// Obraz jest na ekranie.
    pub fn note_refreshed(&mut self, crc: u32) {
        let next = self.get_u16(ATTR_REFRESH_SEQ).wrapping_add(1);
        self.set(ATTR_REFRESH_SEQ, ZclValue::U16(next));
        self.set(ATTR_SHOWN_CRC, ZclValue::U32(crc));
        self.images.mark_shown(crc);
    }

    /// Po restarcie: obraz z poprzedniego uruchomienia nadal jest na ekranie.
    pub fn restore_shown(&mut self, crc: u32) {
        self.set(ATTR_SHOWN_CRC, ZclValue::U32(crc));
    }

    pub fn note_tap(&mut self) {
        let next = self.get_u16(ATTR_TAP_COUNT).wrapping_add(1);
        self.set(ATTR_TAP_COUNT, ZclValue::U16(next));
    }

    pub fn set_panel(&mut self, colors: Colors, text: &[u8]) {
        self.set(ATTR_PANEL_COLORS, ZclValue::U8(colors as u8));
        if let Ok(text) = heapless::Vec::from_slice(text) {
            self.set(ATTR_PANEL_TYPE, ZclValue::CharString(text));
        }
    }

    pub fn set_measurements(&mut self, battery_mv: u16, centi_celsius: i16) {
        self.set(ATTR_BATTERY_MV, ZclValue::U16(battery_mv));
        let fixed = (i32::from(centi_celsius) * 256 / 100) as i16;
        self.set(ATTR_PANEL_TEMP, ZclValue::U16(fixed as u16));
    }

    pub fn request_show(&mut self) {
        self.show = true;
    }

    /// Czy trzeba narysowac aktywny obraz (kasuje prosbe).
    pub fn take_show(&mut self) -> bool {
        core::mem::take(&mut self.show)
    }

    /// Czy od ostatniego pytania przyszla komenda obrazu (kasuje znacznik).
    pub fn take_activity(&mut self) -> bool {
        core::mem::take(&mut self.activity)
    }

    fn command(&mut self, id: u8, payload: &[u8]) -> Result<(), ZclStatus> {
        match id {
            CMD_IMG_BEGIN => {
                let [l0, l1, l2, l3, c0, c1, c2, c3, format] = *payload else {
                    return Err(ZclStatus::MalformedCommand);
                };
                self.accepted = None;
                self.images
                    .begin(
                        u32::from_le_bytes([l0, l1, l2, l3]),
                        u32::from_le_bytes([c0, c1, c2, c3]),
                        format,
                    )
                    .map_err(status)
            }
            CMD_IMG_DATA => {
                let Some((offset, bytes)) = payload.split_first_chunk::<4>() else {
                    return Err(ZclStatus::MalformedCommand);
                };
                self.images
                    .data(u32::from_le_bytes(*offset), bytes)
                    .map_err(status)
            }
            CMD_IMG_END => {
                let show = matches!(payload, [1, ..]);
                // Powtorka po zgubionym potwierdzeniu.
                if !self.images.uploading()
                    && self.accepted.is_some()
                    && self.accepted == self.images.active().map(|info| info.crc)
                {
                    return Ok(());
                }
                let info = self.images.end().map_err(status)?;
                self.accepted = Some(info.crc);
                self.show |= show;
                Ok(())
            }
            CMD_IMG_ABORT => {
                self.images.abort();
                Ok(())
            }
            CMD_IMG_SHOW => {
                if self.images.active().is_none() {
                    return Err(ZclStatus::NotFound);
                }
                self.show = true;
                Ok(())
            }
            _ => Err(ZclStatus::UnsupClusterCommand),
        }
    }
}

const fn status(error: StoreError) -> ZclStatus {
    match error {
        StoreError::BadHeader => ZclStatus::InvalidField,
        StoreError::TooLong => ZclStatus::InsufficientSpace,
        StoreError::BadOffset | StoreError::Incomplete => ZclStatus::InvalidValue,
        StoreError::NoUpload => ZclStatus::ActionDenied,
        StoreError::BadCrc | StoreError::BadImage => ZclStatus::InvalidImage,
        StoreError::Flash => ZclStatus::HardwareFailure,
    }
}

impl<F: Nor> Cluster for PanelCluster<F> {
    fn cluster_id(&self) -> ClusterId {
        CLUSTER_ID
    }

    fn handle_command(
        &mut self,
        cmd_id: CommandId,
        payload: &[u8],
    ) -> Result<heapless::Vec<u8, 64>, ZclStatus> {
        self.activity = true;
        self.command(cmd_id.0, payload).map(|()| heapless::Vec::new())
    }

    fn attributes(&self) -> &dyn AttributeStoreAccess {
        &self.attributes
    }

    fn attributes_mut(&mut self) -> &mut dyn AttributeStoreMutAccess {
        &mut self.attributes
    }

    fn received_commands(&self) -> heapless::Vec<u8, 32> {
        heapless::Vec::from_slice(&[
            CMD_IMG_BEGIN,
            CMD_IMG_DATA,
            CMD_IMG_END,
            CMD_IMG_ABORT,
            CMD_IMG_SHOW,
        ])
        .unwrap_or_default()
    }

    /// Klaster nie ma ustawien zapisywanych przez uzytkownika.
    fn reset_to_factory_defaults(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crc::crc32;
    use crate::image::tests::{compress, noise};
    use crate::store::tests::MockNor;

    fn cluster() -> PanelCluster<MockNor> {
        PanelCluster::new(ImageStore::open(MockNor::new()))
    }

    fn send(c: &mut PanelCluster<MockNor>, id: u8, payload: &[u8]) -> Result<(), ZclStatus> {
        c.handle_command(CommandId(id), payload).map(|r| assert!(r.is_empty()))
    }

    fn begin(payload: &[u8]) -> Vec<u8> {
        [&(payload.len() as u32).to_le_bytes()[..], &crc32(payload).to_le_bytes(), &[1]].concat()
    }

    #[test]
    fn upload_with_repeats_then_show_once() {
        let mut c = cluster();
        let image = compress(&noise(4, 700));
        assert_eq!(send(&mut c, CMD_IMG_SHOW, &[]), Err(ZclStatus::NotFound));
        assert_eq!(send(&mut c, CMD_IMG_END, &[1]), Err(ZclStatus::ActionDenied));
        send(&mut c, CMD_IMG_BEGIN, &begin(&image)).unwrap();
        for (i, part) in image.chunks(52).enumerate() {
            let frame = [&((i * 52) as u32).to_le_bytes()[..], part].concat();
            send(&mut c, CMD_IMG_DATA, &frame).unwrap();
            send(&mut c, CMD_IMG_DATA, &frame).unwrap();
        }
        assert!(!c.take_show());
        send(&mut c, CMD_IMG_END, &[1]).unwrap();
        assert!(c.take_show());
        // Zgubione potwierdzenie: druga koncowka jest przyjeta, ale nie
        // powoduje drugiego rysowania.
        send(&mut c, CMD_IMG_END, &[1]).unwrap();
        assert!(!c.take_show());
        assert!(c.take_activity() && !c.take_activity());
        assert_eq!(c.images.active().unwrap().crc, crc32(&image));
        send(&mut c, CMD_IMG_SHOW, &[]).unwrap();
        assert!(c.take_show());
    }

    #[test]
    fn errors_are_visible_to_the_sender() {
        let mut c = cluster();
        assert_eq!(send(&mut c, CMD_IMG_BEGIN, &[0; 8]), Err(ZclStatus::MalformedCommand));
        assert_eq!(send(&mut c, CMD_IMG_DATA, &[0; 3]), Err(ZclStatus::MalformedCommand));
        assert_eq!(send(&mut c, 0x77, &[]), Err(ZclStatus::UnsupClusterCommand));
        let mut long = begin(&[1, 2, 3]);
        long[..4].copy_from_slice(&70_000u32.to_le_bytes());
        assert_eq!(send(&mut c, CMD_IMG_BEGIN, &long), Err(ZclStatus::InsufficientSpace));
        send(&mut c, CMD_IMG_BEGIN, &begin(&[1, 2, 3])).unwrap();
        assert_eq!(send(&mut c, CMD_IMG_END, &[1]), Err(ZclStatus::InvalidValue));
        send(&mut c, CMD_IMG_DATA, &[0, 0, 0, 0, 9, 9, 9]).unwrap();
        assert_eq!(send(&mut c, CMD_IMG_END, &[1]), Err(ZclStatus::InvalidImage));
        assert!(!c.take_show());
        // Pelny fragment konwertera miesci sie w limicie ramki stosu (64 B).
        assert!(4 + 52 <= 64);
    }

    #[test]
    fn attributes_report_state() {
        let mut c = cluster();
        c.set_panel(Colors::BlackWhiteRed, b"S12581JS0G12AB");
        c.set_measurements(2_987, 2_150);
        c.set_measurements(2_987, -150);
        c.note_refreshed(0x1234_5678);
        c.note_tap();
        c.note_busy_timeout();
        let get = |id| c.attributes().get(id).cloned().unwrap();
        assert_eq!(get(ATTR_PANEL_COLORS), ZclValue::U8(2));
        assert_eq!(get(ATTR_PANEL_TEMP), ZclValue::U16((-384i16) as u16));
        assert_eq!(get(ATTR_REFRESH_SEQ), ZclValue::U16(1));
        assert_eq!(get(ATTR_SHOWN_CRC), ZclValue::U32(0x1234_5678));
        assert_eq!(get(ATTR_TAP_COUNT), ZclValue::U16(1));
        assert_eq!(get(ATTR_PANEL_STATUS), ZclValue::U8(3));
        assert_eq!(get(ATTR_BATTERY_MV), ZclValue::U16(2_987));
        assert_eq!(c.attributes().len(), 9);
        assert_eq!(c.received_commands().len(), 5);
    }
}
