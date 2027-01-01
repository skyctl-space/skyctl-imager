//! Windows' Plug and Play view (cfgmgr32) of Raspberry Pi's boot ROMs: whether the module is present, its problem code (28: "the drivers for
//! this device are not installed") and the service bound to it (`WinUSB` when Raspberry Pi's driver installer did its work).
//! Compiled on Windows only. NEVER RUN BY ITS AUTHORS ON REAL WINDOWS when written (CI compiles it).

use crate::rpiboot::{BOOT_PRODUCTS, SeenDevice, VENDOR_ID};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_SERVICE, CM_Get_DevNode_Registry_PropertyW, CM_Get_DevNode_Status,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_Locate_DevNodeW,
};

const CR_SUCCESS: u32 = 0;
const CM_GETIDLIST_FILTER_ENUMERATOR: u32 = 0x1;
const CM_GETIDLIST_FILTER_PRESENT: u32 = 0x100;
const CM_LOCATE_DEVNODE_NORMAL: u32 = 0;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The Raspberry Pi boot ROMs Windows knows about right now, each with its problem code and bound service.
pub fn boot_devices() -> Vec<SeenDevice> {
    let mut out = vec![];
    let filter = wide("USB");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    // SAFETY: plain cfgmgr32 calls with buffers of the size the system asked for.
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) != CR_SUCCESS || len == 0 {
            return out;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, flags) != CR_SUCCESS {
            return out;
        }
        for id in buf.split(|c| *c == 0).filter(|s| !s.is_empty()) {
            let text = String::from_utf16_lossy(id).to_ascii_uppercase();
            let Some((v, p)) = parse_id(&text) else {
                continue;
            };
            if v != VENDOR_ID || !BOOT_PRODUCTS.contains(&p) {
                continue;
            }
            let mut inst = 0u32;
            let mut z = id.to_vec();
            z.push(0);
            if CM_Locate_DevNodeW(&mut inst, z.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                continue;
            }
            let (mut status, mut problem) = (0u32, 0u32);
            if CM_Get_DevNode_Status(&mut status, &mut problem, inst, 0) != CR_SUCCESS {
                continue;
            }
            // The service bound to the device (empty or missing when no driver is).
            let mut svc = vec![0u16; 256];
            let mut bytes = (svc.len() * 2) as u32;
            let mut kind = 0u32;
            let driver = if CM_Get_DevNode_Registry_PropertyW(
                inst,
                CM_DRP_SERVICE,
                &mut kind,
                svc.as_mut_ptr().cast(),
                &mut bytes,
                0,
            ) == CR_SUCCESS
            {
                let n = (bytes as usize / 2).min(svc.len());
                let s = String::from_utf16_lossy(&svc[..n]);
                let s = s.trim_end_matches('\0').to_string();
                (!s.is_empty()).then_some(s)
            } else {
                None
            };
            out.push(SeenDevice {
                vendor: v,
                product: p,
                driver,
                problem: Some(problem),
            });
        }
    }
    out
}

/// `USB\VID_0A5C&PID_2711\...` gives the two ids.
pub fn parse_id(id: &str) -> Option<(u16, u16)> {
    let rest = id.strip_prefix("USB\\VID_")?;
    let (v, rest) = rest.split_once("&PID_")?;
    let p = rest.get(..4)?;
    Some((
        u16::from_str_radix(v, 16).ok()?,
        u16::from_str_radix(p, 16).ok()?,
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn instance_ids_give_the_vendor_and_product() {
        assert_eq!(
            super::parse_id("USB\\VID_0A5C&PID_2711\\6&1A2B&0&1"),
            Some((0x0a5c, 0x2711))
        );
        assert_eq!(super::parse_id("PCI\\VEN_8086"), None);
    }
}
