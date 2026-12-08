use windows::Win32::{
    Devices::Display::*, Foundation::*, Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE,
};

// Windows 11 wingdi.h; this flag is absent from the windows-rs metadata.
const DISPLAYCONFIG_PATH_BOOST_REFRESH_RATE: u32 = 0x10;

#[derive(Debug, serde::Serialize)]
pub struct DisplayRate {
    pub device: String,
    pub numerator: u32,
    pub denominator: u32,
}
fn effective_rate(
    physical: Option<DISPLAYCONFIG_RATIONAL>,
    desktop: DISPLAYCONFIG_RATIONAL,
    boosted: bool,
) -> Option<DISPLAYCONFIG_RATIONAL> {
    let valid = |r: &DISPLAYCONFIG_RATIONAL| {
        r.Denominator > 0
            && (2.0..=1000.0).contains(&(f64::from(r.Numerator) / f64::from(r.Denominator)))
    };
    let physical = physical.filter(valid);
    let desktop = Some(desktop).filter(valid);
    if boosted { desktop.or(physical) } else { physical.or(desktop) }
}
impl DisplayRate {
    pub fn hz(&self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }
}

/// Windows 11 exposes a rational *virtual* rate for dynamic-refresh paths.
/// On fixed-rate outputs the target signal describes the physical scanout.
pub fn active_display_rates() -> Vec<DisplayRate> {
    let flags = QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE | QDC_VIRTUAL_REFRESH_RATE_AWARE;
    // Topology may change between sizing and reading the display database.
    for _ in 0..3 {
        let (mut np, mut nm) = (0, 0);
        if unsafe { GetDisplayConfigBufferSizes(flags, &mut np, &mut nm) } != ERROR_SUCCESS {
            break;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let result = unsafe {
            QueryDisplayConfig(
                flags,
                &mut np,
                paths.as_mut_ptr(),
                &mut nm,
                modes.as_mut_ptr(),
                None,
            )
        };
        if result == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if result != ERROR_SUCCESS {
            break;
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        return paths
            .into_iter()
            .filter_map(|path| {
                let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                        size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                        adapterId: path.sourceInfo.adapterId,
                        id: path.sourceInfo.id,
                    },
                    ..Default::default()
                };
                if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } != 0 {
                    return None;
                }
                let target = path.targetInfo;
                let index = unsafe { target.Anonymous.modeInfoIdx };
                let index = if path.flags & DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE != 0 {
                    index >> 16
                } else {
                    index
                };
                let fixed = modes
                    .get(index as usize)
                    .filter(|mode| {
                        mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
                            && mode.id == target.id
                            && mode.adapterId == target.adapterId
                    })
                    .map(|mode| unsafe {
                        mode.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq
                    });
                let rate = effective_rate(
                    fixed,
                    target.refreshRate,
                    path.flags & DISPLAYCONFIG_PATH_BOOST_REFRESH_RATE != 0,
                )?;
                let end = name
                    .viewGdiDeviceName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(name.viewGdiDeviceName.len());
                Some(DisplayRate {
                    device: String::from_utf16_lossy(&name.viewGdiDeviceName[..end]),
                    numerator: rate.Numerator,
                    denominator: rate.Denominator,
                })
            })
            .collect();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_and_dynamic_refresh_paths_select_a_valid_effective_rate() {
        let fractional = DISPLAYCONFIG_RATIONAL { Numerator: 60_000, Denominator: 1001 };
        let physical = DISPLAYCONFIG_RATIONAL { Numerator: 120, Denominator: 1 };
        let rounded = DISPLAYCONFIG_RATIONAL { Numerator: 60, Denominator: 1 };
        let missing = DISPLAYCONFIG_RATIONAL::default();
        assert_eq!(effective_rate(Some(fractional), rounded, false), Some(fractional));
        assert_eq!(effective_rate(Some(physical), fractional, true), Some(fractional));
        assert_eq!(effective_rate(None, rounded, false), Some(rounded));
        assert_eq!(effective_rate(Some(physical), missing, true), Some(physical));
        assert_eq!(effective_rate(Some(missing), missing, false), None);
    }
}
