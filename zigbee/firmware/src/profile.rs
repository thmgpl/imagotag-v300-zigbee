//! Punkt koncowy Zigbee: bateria (0x0001) i klaster obrazu (0xFC00).

use sensor_sed_app::EnvironmentalSensorProfile;
use tag_core::cluster::{
    ATTR_BATTERY_MV, ATTR_PANEL_STATUS, ATTR_PANEL_TEMP, ATTR_REFRESH_SEQ, ATTR_TAP_COUNT,
    CLUSTER_ID, PanelCluster,
};
use zigbee_mac::MacDriver;
use zigbee_runtime::builder::EndpointBuilder;
use zigbee_runtime::profile::{
    ApplicationClusters, ApplicationProfile, BatteryMeasurement, ExpectedReportClusters,
    ProfileError, TemperatureHumidityMeasurement,
};
use zigbee_runtime::role::DeviceRole;
use zigbee_runtime::{ClusterRef, ZigbeeDevice};
use zigbee_zcl::clusters::power_config::{ATTR_BATTERY_PERCENTAGE_REMAINING, PowerConfigCluster};
use zigbee_zcl::data_types::{ZclDataType, ZclValue};
use zigbee_zcl::foundation::reporting::{ReportDirection, ReportingConfig};
use zigbee_zcl::{AttributeId, ClusterId, DeviceId};

use crate::spi_flash::ExtFlash;

pub const MANUFACTURER: &str = "imagotag";
pub const MODEL: &str = "RFRTx035B";
pub const SW_BUILD: &str = env!("CARGO_PKG_VERSION");
pub const DATE_CODE: &str = "20261225";
pub const ENDPOINT: u8 = 1;

pub struct TagProfile {
    power: PowerConfigCluster,
    pub panel: PanelCluster<ExtFlash>,
}

impl TagProfile {
    pub fn new(panel: PanelCluster<ExtFlash>) -> Self {
        let mut power = PowerConfigCluster::new();
        power.set_battery_voltage(0xFF);
        power.set_battery_percentage(0xFF);
        power.set_battery_size(0xFF); // "inna": CR2450
        power.set_battery_quantity(5);
        power.set_battery_rated_voltage(30);
        Self { power, panel }
    }
}

impl ApplicationProfile for TagProfile {
    fn endpoint(&self) -> u8 {
        ENDPOINT
    }

    fn profile_id(&self) -> u16 {
        zigbee_aps::PROFILE_HOME_AUTOMATION
    }

    fn device_id(&self) -> DeviceId {
        DeviceId::SIMPLE_SENSOR
    }

    fn configure_endpoint(&self, endpoint: EndpointBuilder) -> EndpointBuilder {
        endpoint
            .cluster_server(ClusterId::BASIC)
            .cluster_server(ClusterId::IDENTIFY)
            .cluster_server(ClusterId::POWER_CONFIG)
            .cluster_server(CLUSTER_ID)
    }

    fn collect_clusters<'a>(
        &'a mut self,
        clusters: &mut ApplicationClusters<'a>,
    ) -> Result<(), ProfileError> {
        let Self { power, panel } = self;
        clusters
            .push(ClusterRef {
                endpoint: ENDPOINT,
                cluster: power,
            })
            .map_err(|_| ProfileError::TooManyClusters)?;
        clusters
            .push(ClusterRef {
                endpoint: ENDPOINT,
                cluster: panel,
            })
            .map_err(|_| ProfileError::TooManyClusters)
    }

    fn expected_report_cluster_ids(&self, out: &mut ExpectedReportClusters) {
        let _ = out.push(ClusterId::POWER_CONFIG.0);
        let _ = out.push(CLUSTER_ID.0);
    }

    fn configure_default_reporting<M: MacDriver, R: DeviceRole>(
        &self,
        device: &mut ZigbeeDevice<M, R>,
    ) -> Result<(), ProfileError> {
        type Row = (ClusterId, AttributeId, ZclDataType, u16, u16, ZclValue);
        let rows: [Row; 6] = [
            (
                ClusterId::POWER_CONFIG,
                ATTR_BATTERY_PERCENTAGE_REMAINING,
                ZclDataType::U8,
                600,
                21_600,
                ZclValue::U8(4),
            ),
            (CLUSTER_ID, ATTR_PANEL_STATUS, ZclDataType::U8, 0, 21_600, ZclValue::U8(1)),
            (CLUSTER_ID, ATTR_REFRESH_SEQ, ZclDataType::U16, 0, 21_600, ZclValue::U16(1)),
            (CLUSTER_ID, ATTR_TAP_COUNT, ZclDataType::U16, 0, 21_600, ZclValue::U16(1)),
            (CLUSTER_ID, ATTR_BATTERY_MV, ZclDataType::U16, 600, 21_600, ZclValue::U16(20)),
            // 1 stopien w formacie 8.8.
            (CLUSTER_ID, ATTR_PANEL_TEMP, ZclDataType::U16, 600, 3_600, ZclValue::U16(256)),
        ];
        for (cluster, attribute_id, data_type, min_interval, max_interval, change) in rows {
            device
                .reporting_mut()
                .configure_for_cluster(
                    ENDPOINT,
                    cluster.0,
                    ReportingConfig {
                        direction: ReportDirection::Send,
                        attribute_id,
                        data_type,
                        min_interval,
                        max_interval,
                        reportable_change: Some(change),
                    },
                )
                .map_err(ProfileError::Reporting)?;
        }
        Ok(())
    }
}

impl EnvironmentalSensorProfile for TagProfile {
    /// Temperatura etykiety trafia do klastra obrazu, nie do osobnych.
    fn update_environment(&mut self, _measurement: TemperatureHumidityMeasurement) {}

    fn update_pressure(&mut self, _tenth_kpa: i16) {}

    fn update_battery(&mut self, measurement: BatteryMeasurement) {
        self.power.set_battery_voltage(measurement.voltage_100mv);
        self.power
            .set_battery_percentage(measurement.percentage_remaining);
    }
}
