#[cfg(test)]
pub(crate) mod tests;

use crate::Error;
use std::{ffi::CString, num::NonZeroU32, str::FromStr};

/// Lumen patch: Android's handle (`Network.getNetworkHandle()`) of the VPN to pin sockets to, 0 = none.
/// An app can't count on SO_BINDTODEVICE there, so sockets are tied to the network itself.
pub static ANDROID_NETWORK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct BindDevice {
    /// Lumen patch: ANDROID_NETWORK when this was made.
    #[allow(unused)]
    network: u64,
    #[allow(unused)]
    index: NonZeroU32,
    #[allow(unused)]
    name: CString,
}

impl BindDevice {
    #[cfg(not(windows))]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        let name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;

        let network = ANDROID_NETWORK.load(std::sync::atomic::Ordering::SeqCst);
        // Without a network there is nothing to pin to: refuse, never go on unprotected.
        if cfg!(target_os = "android") && network == 0 { return Err(Error::BindDeviceInvalid); }
        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        // The index is only used for local discovery, which Lumen turns off with a VPN; some phones refuse to tell it.
        let index = if cfg!(target_os = "android") { index.max(1) } else { index };
        let index = NonZeroU32::new(index)
            .ok_or_else(|| Error::BindDeviceInvalidError(std::io::Error::last_os_error()))?;
        Ok(Self { network, index, name })
    }

    // Lumen patch: Windows support. Adapters are looked up by their friendly name
    // ("Ethernet", "ProtonVPN", …) and sockets are pinned with IP_UNICAST_IF / IPV6_UNICAST_IF.
    #[cfg(windows)]
    pub fn new_from_name(name: &str) -> crate::Result<Self> {
        use network_interface::{NetworkInterface, NetworkInterfaceConfig};
        let nics = NetworkInterface::show().map_err(|_| Error::BindDeviceInvalid)?;
        let nic = nics.iter().find(|n| n.name == name).ok_or(Error::BindDeviceInvalid)?;
        let index = NonZeroU32::new(nic.index).ok_or(Error::BindDeviceInvalid)?;
        let name = CString::new(name).map_err(|_| Error::BindDeviceInvalid)?;
        Ok(Self { network: 0, index, name })
    }

    pub fn index(&self) -> NonZeroU32 {
        self.index
    }

    pub fn name(&self) -> &str {
        // We constructed from a string so this can't fail
        unsafe { std::str::from_utf8_unchecked(self.name.to_bytes()) }
    }

    #[cfg(target_os = "macos")]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        if is_v6 {
            sref.bind_device_by_index_v6(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        } else {
            sref.bind_device_by_index_v4(Some(self.index))
                .map_err(Error::BindDeviceSetDeviceError)
        }
    }

    // Lumen patch: the socket dies with the VPN's network and can't move to another one.
    #[cfg(target_os = "android")]
    pub fn bind_sref(&self, sref: &socket2::Socket, _is_v6: bool) -> crate::Result<()> {
        use std::os::fd::AsRawFd;
        #[link(name = "android")]
        unsafe extern "C" {
            fn android_setsocknetwork(network: u64, fd: i32) -> i32;
        }
        if unsafe { android_setsocknetwork(self.network, sref.as_raw_fd()) } != 0 {
            return Err(Error::BindDeviceSetDeviceError(std::io::Error::last_os_error()));
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "android", windows)))]
    pub fn bind_sref(&self, sref: &socket2::Socket, _is_v6: bool) -> crate::Result<()> {
        let name = self.name.as_bytes_with_nul();
        sref.bind_device(Some(name))
            .map_err(Error::BindDeviceSetDeviceError)
    }

    #[cfg(windows)]
    pub fn bind_sref(&self, sref: &socket2::Socket, is_v6: bool) -> crate::Result<()> {
        use std::os::windows::io::AsRawSocket;
        #[link(name = "ws2_32")]
        unsafe extern "system" {
            fn setsockopt(s: usize, level: i32, optname: i32, optval: *const u8, optlen: i32) -> i32;
        }
        const IPPROTO_IP: i32 = 0;
        const IPPROTO_IPV6: i32 = 41;
        const IP_UNICAST_IF: i32 = 31;
        const IPV6_UNICAST_IF: i32 = 31;
        let s = sref.as_raw_socket() as usize;
        let idx = self.index.get();
        // IPv4 wants the index in network byte order, IPv6 in host byte order.
        let v4 = idx.to_be();
        let rc4 = unsafe { setsockopt(s, IPPROTO_IP, IP_UNICAST_IF, &v4 as *const u32 as *const u8, 4) };
        if is_v6 {
            let rc6 = unsafe { setsockopt(s, IPPROTO_IPV6, IPV6_UNICAST_IF, &idx as *const u32 as *const u8, 4) };
            if rc6 != 0 {
                return Err(Error::BindDeviceSetDeviceError(std::io::Error::last_os_error()));
            }
        } else if rc4 != 0 {
            return Err(Error::BindDeviceSetDeviceError(std::io::Error::last_os_error()));
        }
        Ok(())
    }
}

impl FromStr for BindDevice {
    type Err = crate::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new_from_name(s)
    }
}
