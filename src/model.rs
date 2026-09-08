use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceModel {
    Dv1,
    Dv3,
    Dv10,
    #[default]
    Unknown,
}

impl DeviceModel {
    pub fn max_frequency_mhz(self) -> f64 {
        match self {
            DeviceModel::Dv1 | DeviceModel::Dv10 => 1300.0,
            DeviceModel::Dv3 => 3000.0,
            DeviceModel::Unknown => 1300.0,
        }
    }

    pub fn supports_tetra_tc(self) -> bool {
        matches!(self, DeviceModel::Dv1 | DeviceModel::Dv3)
    }

    pub fn supports_tetra_slot(self) -> bool {
        matches!(self, DeviceModel::Dv1 | DeviceModel::Dv3)
    }

    pub fn supports_vfo_search(self) -> bool {
        !matches!(self, DeviceModel::Dv10)
    }

    pub fn supports_audio_gain(self) -> bool {
        !matches!(self, DeviceModel::Dv10)
    }

    pub fn supports_gssi(self) -> bool {
        matches!(self, DeviceModel::Dv1 | DeviceModel::Dv3 | DeviceModel::Dv10)
    }
}

pub fn detect_model(line: &str) -> DeviceModel {
    let upper = line.to_ascii_uppercase();
    if upper.contains("AR-DV10") {
        DeviceModel::Dv10
    } else if upper.contains("AR-DV3") {
        DeviceModel::Dv3
    } else if upper.contains("AR-DV1") {
        DeviceModel::Dv1
    } else {
        DeviceModel::Unknown
    }
}
