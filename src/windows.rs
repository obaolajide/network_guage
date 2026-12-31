use crate::sampler::Adapter;
use std::{collections::HashSet, ffi::c_void, io, ptr};
use windows_sys::Win32::{
    Foundation::SYSTEMTIME,
    NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, GetIpForwardTable2, MIB_IF_TABLE2, MIB_IPFORWARD_TABLE2,
    },
    Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC},
    System::SystemInformation::GetSystemTime,
};

// Own the API allocation, including when conversion returns early or panics.
struct MibAllocation(*mut c_void);
impl Drop for MibAllocation {
    fn drop(&mut self) {
        // SAFETY: this non-null pointer was allocated by a successful MIB table API call.
        unsafe { FreeMibTable(self.0) };
    }
}

pub struct Snapshot {
    pub adapters: Vec<Adapter>,
    pub route_warning: Option<String>,
}

#[cfg(feature = "desktop")]
pub struct Runtime(std::marker::PhantomData<*mut ()>);
#[cfg(feature = "desktop")]
impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: the non-Send guard balances initialization on its own thread.
        unsafe { windows::Win32::System::WinRT::RoUninitialize() };
    }
}
#[cfg(feature = "desktop")]
pub fn initialize_runtime() -> io::Result<Runtime> {
    // Keep the MTA alive for the application lifetime: Windows bindings cache
    // agile activation factories across individual Wi-Fi and attribution calls.
    unsafe {
        windows::Win32::System::WinRT::RoInitialize(
            windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
        )
    }
    .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Runtime(std::marker::PhantomData))
}

fn api_error(api: &str, code: u32) -> io::Error {
    io::Error::other(format!(
        "{api}: {} (Windows error {code})",
        io::Error::from_raw_os_error(code as i32)
    ))
}

fn default_routes() -> io::Result<(HashSet<u32>, HashSet<u32>)> {
    let mut table: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
    // SAFETY: valid writable out-pointer; Windows allocates the result.
    let code = unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table) };
    if code != 0 {
        return Err(api_error("GetIpForwardTable2", code));
    }
    if table.is_null() {
        return Err(io::Error::other("GetIpForwardTable2 returned a null table"));
    }
    let _allocation = MibAllocation(table.cast());
    let (mut v4, mut v6) = (HashSet::new(), HashSet::new());
    // SAFETY: successful API allocation contains NumEntries rows. addr_of! preserves
    // the ABI's field alignment without making a reference to the one-element array.
    let rows = unsafe {
        std::slice::from_raw_parts(
            ptr::addr_of!((*table).Table)
                .cast::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_IPFORWARD_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    for row in rows {
        if row.DestinationPrefix.PrefixLength == 0 && row.ValidLifetime > 0 && !row.Loopback {
            // SAFETY: si_family is the common address-family tag of SOCKADDR_INET.
            match unsafe { row.DestinationPrefix.Prefix.si_family } {
                AF_INET => {
                    v4.insert(row.InterfaceIndex);
                }
                AF_INET6 => {
                    v6.insert(row.InterfaceIndex);
                }
                _ => {}
            }
        }
    }
    Ok((v4, v6))
}

pub fn snapshot() -> io::Result<Snapshot> {
    #[cfg(feature = "desktop")]
    let wifi = connected_wifi().unwrap_or_default();
    let routes = default_routes();
    let route_warning = routes.as_ref().err().map(ToString::to_string);
    let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
    // SAFETY: valid writable out-pointer; Windows allocates the result.
    let code = unsafe { GetIfTable2(&mut table) };
    if code != 0 {
        return Err(api_error("GetIfTable2", code));
    }
    if table.is_null() {
        return Err(io::Error::other("GetIfTable2 returned a null table"));
    }
    let _allocation = MibAllocation(table.cast());
    // SAFETY: table layout and length are supplied by Windows; the allocation stays
    // alive until all rows have been copied to owned Rust values.
    let rows = unsafe {
        std::slice::from_raw_parts(
            ptr::addr_of!((*table).Table)
                .cast::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let mut adapters = Vec::with_capacity(rows.len());
    for row in rows {
        let guid = row.InterfaceGuid;
        let state = match row.OperStatus {
            1 => "up",
            2 => "down",
            3 => "testing",
            4 => "unknown",
            5 => "dormant",
            6 => "not-present",
            7 => "lower-layer-down",
            _ => "unknown",
        };
        let default_route = match routes.as_ref() {
            Err(_) => "unavailable",
            Ok(_) if row.OperStatus != 1 => "none (not up)",
            Ok((v4, v6)) => match (
                v4.contains(&row.InterfaceIndex),
                v6.contains(&row.InterfaceIndex),
            ) {
                (true, true) => "IPv4+IPv6 candidate",
                (true, false) => "IPv4 candidate",
                (false, true) => "IPv6 candidate",
                _ => "none",
            },
        };
        adapters.push(Adapter {
            // SAFETY: Value exposes the complete initialized NET_LUID union storage.
            id: unsafe { row.InterfaceLuid.Value },
            guid: format!(
                "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                guid.data1,
                guid.data2,
                guid.data3,
                guid.data4[0],
                guid.data4[1],
                guid.data4[2],
                guid.data4[3],
                guid.data4[4],
                guid.data4[5],
                guid.data4[6],
                guid.data4[7]
            ),
            index: row.InterfaceIndex,
            name: utf16(&row.Alias),
            wifi_ssid: {
                #[cfg(feature = "desktop")]
                {
                    wifi.get(&format!(
                        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                        guid.data1,
                        guid.data2,
                        guid.data3,
                        guid.data4[0],
                        guid.data4[1],
                        guid.data4[2],
                        guid.data4[3],
                        guid.data4[4],
                        guid.data4[5],
                        guid.data4[6],
                        guid.data4[7]
                    ))
                    .cloned()
                }
                #[cfg(not(feature = "desktop"))]
                {
                    None
                }
            },
            description: utf16(&row.Description),
            kind: match row.Type {
                6 => "Ethernet",
                24 => "loopback",
                71 => "Wi-Fi",
                131 => "tunnel",
                243 | 244 => "mobile-broadband",
                _ => "other",
            },
            state,
            up: row.OperStatus == 1,
            default_route,
            received: row.InOctets,
            sent: row.OutOctets,
        });
    }
    adapters.sort_by_key(|row| row.index);
    Ok(Snapshot {
        adapters,
        route_warning,
    })
}

// SSID-only API: no scan, BSSID collection, or location permission request.
#[cfg(feature = "desktop")]
fn connected_wifi() -> windows::core::Result<std::collections::HashMap<String, String>> {
    use windows::{
        Networking::Connectivity::NetworkInformation,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }
    // SAFETY: initialized and balanced on this calling thread.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
    let _apartment = Apartment;
    let mut result = std::collections::HashMap::new();
    for profile in NetworkInformation::GetConnectionProfiles()? {
        if !profile.IsWlanConnectionProfile().unwrap_or(false) {
            continue;
        }
        let connection = (|| -> windows::core::Result<_> {
            let id = profile.NetworkAdapter()?.NetworkAdapterId()?;
            let ssid = profile
                .WlanConnectionProfileDetails()?
                .GetConnectedSsid()?
                .to_string();
            Ok((format!("{id:?}").to_lowercase(), ssid))
        })();
        if let Ok((id, ssid)) = connection {
            if !ssid.is_empty() {
                result.insert(id, ssid);
            }
        }
    }
    Ok(result)
}

fn utf16(value: &[u16]) -> String {
    let len = value.iter().position(|&ch| ch == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..len])
}

pub fn timestamp() -> String {
    let mut time = SYSTEMTIME::default();
    // SAFETY: GetSystemTime initializes the supplied SYSTEMTIME value.
    unsafe { GetSystemTime(&mut time) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    )
}
