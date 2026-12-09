use std::{ffi, net, ptr};

pub struct ResolveResult {
    root: *mut libc::addrinfo,
    entry: *const libc::addrinfo,
}

impl Iterator for ResolveResult {
    type Item = net::SocketAddr;

    fn next(&mut self) -> Option<Self::Item> {
        if self.entry.is_null() {
            return None;
        }
        let entry = unsafe { &*self.entry };
        self.entry = entry.ai_next;
        match entry.ai_family {
            libc::AF_INET => {
                if (entry.ai_addrlen as usize) < size_of::<libc::sockaddr_in>() {
                    return None;
                }
                let addr = unsafe { &*entry.ai_addr.cast::<libc::sockaddr_in>() };
                Some(net::SocketAddr::V4(net::SocketAddrV4::new(
                    net::Ipv4Addr::from(addr.sin_addr.s_addr.to_ne_bytes()),
                    u16::from_be(addr.sin_port),
                )))
            }

            libc::AF_INET6 => {
                if (entry.ai_addrlen as usize) < size_of::<libc::sockaddr_in6>() {
                    return None;
                }
                let addr = unsafe { &*entry.ai_addr.cast::<libc::sockaddr_in6>() };
                Some(net::SocketAddr::V6(net::SocketAddrV6::new(
                    net::Ipv6Addr::from(addr.sin6_addr.s6_addr),
                    u16::from_be(addr.sin6_port),
                    0,
                    0,
                )))
            }

            _ => None,
        }
    }
}

impl Drop for ResolveResult {
    fn drop(&mut self) {
        unsafe { libc::freeaddrinfo(self.root) }
    }
}

pub fn resolve(domain_port: &str) -> Result<ResolveResult, String> {
    let (domain, port) = domain_port
        .split_once(':')
        .ok_or_else(|| format!("The '{}' is not in the format <domain>:<port>", domain_port))?;
    let dn = ffi::CString::new(domain)
        .map_err(|_| format!("Invalid CString domain name: {}", domain))?;
    let po = ffi::CString::new(port).map_err(|_| format!("Invalid CString port: {}", port))?;
    let hints = libc::addrinfo {
        ai_flags: libc::AI_ALL,
        ai_family: libc::AF_UNSPEC, // IPv4 and IPv6
        ai_socktype: 0,
        ai_protocol: 0,
        ai_addrlen: 0,
        ai_addr: ptr::null_mut(),
        ai_canonname: ptr::null_mut(),
        ai_next: ptr::null_mut(),
    };
    let mut entry: *mut libc::addrinfo = ptr::null_mut();

    let res = unsafe { libc::getaddrinfo(dn.as_ptr(), po.as_ptr(), &hints, &mut entry) };
    if res != 0 {
        let err_msg = unsafe { ffi::CStr::from_ptr(libc::gai_strerror(res)) }
            .to_string_lossy()
            .into_owned();
        return Err(err_msg);
    }

    Ok(ResolveResult {
        root: entry,
        entry: entry,
    })
}
