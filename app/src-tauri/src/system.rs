//! macOS system calls the app needs beyond sampling: the default route, the ARP table, the sweep that
//! fills it, host names, the boot time and running a script as administrator.

use std::ffi::{CStr, c_int};
use std::net::{Ipv4Addr, UdpSocket};
use std::process::{Command, Stdio};

use bandwise_core::{Device, parse_arp_table};

/// The interface and router that internet traffic leaves through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub interface: String,
    pub gateway: String,
}

/// Reads `route -n get default` output; `None` without both an interface and a gateway.
fn parse_route(output: &str) -> Option<Route> {
    let field = |name: &str| {
        output.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == name).then(|| value.trim().to_string())
        })
    };
    Some(Route {
        interface: field("interface")?,
        gateway: field("gateway")?,
    })
}

/// The current default route, if the Mac is connected.
pub fn default_route() -> Option<Route> {
    let output = Command::new("/sbin/route")
        .args(["-n", "get", "default"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    parse_route(&String::from_utf8_lossy(&output.stdout))
}

/// The interface's IPv4 address and netmask.
pub fn ipv4_address(interface: &str) -> Option<(Ipv4Addr, Ipv4Addr)> {
    let mut list = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list` with a linked list that stays valid until freeifaddrs.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut found = None;
    let mut cursor = list;
    while !cursor.is_null() && found.is_none() {
        // SAFETY: `cursor` is a non-null node of the list, whose pointers are null or valid; an
        // AF_INET address and its netmask are `sockaddr_in` values.
        unsafe {
            let entry = &*cursor;
            if !entry.ifa_addr.is_null()
                && !entry.ifa_netmask.is_null()
                && c_int::from((*entry.ifa_addr).sa_family) == libc::AF_INET
                && CStr::from_ptr(entry.ifa_name).to_bytes() == interface.as_bytes()
            {
                let ip = |address: *mut libc::sockaddr| {
                    let address = &*address.cast::<libc::sockaddr_in>();
                    Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))
                };
                found = Some((ip(entry.ifa_addr), ip(entry.ifa_netmask)));
            }
            cursor = entry.ifa_next;
        }
    }
    // SAFETY: `list` came from getifaddrs and is not used again.
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Reads the ARP table inside this process. macOS grants Local Network access to the app but not to
/// child processes such as `arp`, which see an empty table even when the user has allowed it.
pub fn arp_table() -> Vec<Device> {
    let mut mib = [
        libc::CTL_NET,
        libc::PF_ROUTE,
        0,
        libc::AF_INET,
        libc::NET_RT_FLAGS,
        libc::RTF_LLINFO,
    ];
    let names = mib.len() as libc::c_uint;
    let mut needed = 0usize;
    let null = std::ptr::null_mut();
    // SAFETY: with no buffer, sysctl only writes the size it would need.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), names, null, &mut needed, null, 0) } != 0
        || needed == 0
    {
        return Vec::new();
    }
    // Headroom for entries the sweep adds between sizing and reading.
    let mut buffer = vec![0u8; needed + needed / 2];
    let mut size = buffer.len();
    // SAFETY: sysctl writes at most `size` bytes into the buffer and sets `size` to what it wrote.
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            names,
            buffer.as_mut_ptr().cast(),
            &mut size,
            null,
            0,
        )
    };
    if status != 0 {
        return Vec::new();
    }
    parse_arp_table(&buffer[..size.min(buffer.len())])
}

/// The name the local network's DNS (usually the router) gives an address, if any.
pub fn host_name(ip: &str) -> Option<String> {
    let ip: Ipv4Addr = ip.parse().ok()?;
    let address = libc::sockaddr_in {
        sin_len: size_of::<libc::sockaddr_in>() as u8,
        sin_family: libc::AF_INET as libc::sa_family_t,
        sin_port: 0,
        sin_addr: libc::in_addr {
            s_addr: u32::from(ip).to_be(),
        },
        sin_zero: [0; 8],
    };
    let mut host = [0 as libc::c_char; libc::NI_MAXHOST as usize];
    // SAFETY: the address is a complete sockaddr_in of the given length, and getnameinfo writes a
    // NUL-terminated name of at most `host.len()` bytes.
    let status = unsafe {
        libc::getnameinfo(
            (&raw const address).cast(),
            size_of::<libc::sockaddr_in>() as libc::socklen_t,
            host.as_mut_ptr(),
            host.len() as libc::socklen_t,
            std::ptr::null_mut(),
            0,
            libc::NI_NAMEREQD,
        )
    };
    if status != 0 {
        return None;
    }
    // SAFETY: getnameinfo succeeded, so `host` holds a NUL-terminated string.
    let name = unsafe { CStr::from_ptr(host.as_ptr()) };
    Some(name.to_string_lossy().into_owned())
}

/// Sends an empty UDP datagram to the discard port of every host so the kernel resolves each one
/// over ARP; devices that answer then appear in the ARP table. Nothing listens for replies.
pub fn sweep(hosts: &[String]) {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        return;
    };
    for host in hosts {
        if let Ok(ip) = host.parse::<Ipv4Addr>() {
            let _ = socket.send_to(&[], (ip, 9));
        }
    }
}

/// When the Mac started, in seconds since the Unix epoch; 0 if it cannot be read.
pub fn boot_time() -> i64 {
    let mut boot = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut size = size_of::<libc::timeval>();
    // SAFETY: the name is NUL-terminated and sysctlbyname writes at most `size` bytes into `boot`.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&raw mut boot).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status == 0 { boot.tv_sec } else { 0 }
}

/// Runs an AppleScript with `osascript`; a script made by `throttle::apple_script` asks for the
/// administrator password. The error is what the script printed, such as "User canceled."
pub fn run_apple_script(script: &str) -> Result<(), String> {
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// True when `error`, from `run_apple_script`, says the user dismissed the password prompt.
pub fn prompt_cancelled(error: &str) -> bool {
    // AppleScript's number for a cancel; the words before it follow the user's language.
    error.contains("(-128)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dismissed_password_prompt_is_told_from_a_failure() {
        assert!(prompt_cancelled(
            "0:354: execution error: User cancelled. (-128)"
        ));
        assert!(prompt_cancelled(
            "0:354: execution error: User canceled. (-128)"
        ));
        assert!(!prompt_cancelled(
            "0:354: execution error: pfctl: Syntax error in config file (1)"
        ));
        assert!(!prompt_cancelled(""));
    }

    #[test]
    fn route_output_needs_an_interface_and_a_gateway() {
        let output = "   route to: default\ndestination: default\n       mask: default\n    gateway: 192.168.1.1\n  interface: en0\n      flags: <UP,GATEWAY,DONE,STATIC,PRCLONING,GLOBAL>\n";
        assert_eq!(
            parse_route(output),
            Some(Route {
                interface: "en0".to_string(),
                gateway: "192.168.1.1".to_string(),
            })
        );
        assert_eq!(
            parse_route("route: writing to routing socket: not in table\n"),
            None
        );
        assert_eq!(parse_route("  interface: en0\n"), None);
    }

    #[test]
    fn reads_the_boot_time_the_loopback_address_and_the_arp_table() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        assert!((1..=now).contains(&boot_time()));
        assert_eq!(
            ipv4_address("lo0"),
            Some((Ipv4Addr::LOCALHOST, Ipv4Addr::new(255, 0, 0, 0)))
        );
        assert_eq!(ipv4_address("nothing9"), None);
        assert_eq!(host_name("not an address"), None);
        // Without Local Network access the table is empty, so only its shape can be checked.
        for device in arp_table() {
            assert!(device.ip.parse::<Ipv4Addr>().is_ok());
            assert_eq!(device.mac.split(':').count(), 6);
        }
        sweep(&["127.0.0.1".to_string(), "bad".to_string()]);
    }
}
