#![no_std]
#![no_main]

use aya_ebpf::maps::Array as BpfArray;
use aya_ebpf::maps::XskMap as BpfXskMap;
use aya_ebpf::{bindings::xdp_action, programs::XdpContext};
//use aya_log_ebpf::info as log_info;
use core::{mem, panic, ptr};
use network_types::{eth, ip};

#[panic_handler]
fn panic(_: &panic::PanicInfo) -> ! {
    loop {}
}

// Keep the arrays size equal to the most common cache line size, for now
#[aya_ebpf::macros::map]
static ORIGINS_IPV4: BpfArray<u32> = BpfArray::with_max_entries(16, 0);
#[aya_ebpf::macros::map]
static ORIGINS_IPV6: BpfArray<u128> = BpfArray::with_max_entries(4, 0);
#[aya_ebpf::macros::map]
static RX_SOCKS: BpfXskMap = BpfXskMap::with_max_entries(128, 0);

#[aya_ebpf::macros::xdp]
pub fn xdp_redirect(ctx: XdpContext) -> u32 {
    let ethhdr: *const eth::EthHdr = ptr_at(&ctx, 0);
    if ethhdr.is_null() {
        return xdp_action::XDP_PASS;
    }
    match unsafe { (*ethhdr).ether_type() } {
        Ok(eth::EtherType::Ipv4) => {
            let iphdr: *const ip::Ipv4Hdr = ptr_at(&ctx, eth::EthHdr::LEN);
            if iphdr.is_null() || !contains(&ORIGINS_IPV4, unsafe { (*iphdr).src_addr().to_bits() })
            {
                return xdp_action::XDP_PASS;
            }
        }
        Ok(eth::EtherType::Ipv6) => {
            let iphdr: *const ip::Ipv6Hdr = ptr_at(&ctx, eth::EthHdr::LEN);
            if iphdr.is_null() || !contains(&ORIGINS_IPV6, unsafe { (*iphdr).src_addr().to_bits() })
            {
                return xdp_action::XDP_PASS;
            }
        }
        _ => {
            return xdp_action::XDP_PASS;
        }
    };
    RX_SOCKS
        .redirect(ctx.rx_queue_index(), 0)
        .unwrap_or(xdp_action::XDP_PASS)
}

#[inline(always)]
fn ptr_at<T>(ctx: &XdpContext, offset: usize) -> *const T {
    let (beg, end) = (ctx.data(), ctx.data_end());
    if end - beg < offset + mem::size_of::<T>() {
        return ptr::null();
    }
    let addr = beg + offset;
    if addr % mem::align_of::<T>() != 0 {
        return ptr::null();
    }
    addr as *const T
}

#[inline(always)]
fn contains<T>(_arr: &BpfArray<T>, _num: T) -> bool {
    // TODO:
    false
}

/*
// (2)
fn block_ip(address: u32) -> bool {
    unsafe { BLOCKLIST.get(&address).is_some() }
}

fn try_xdp_firewall(ctx: XdpContext) -> Result<u32, ()> {
    let ethhdr: *const EthHdr = unsafe { ptr_at(&ctx, 0)? };
    match unsafe { (*ethhdr).ether_type() } {
        Ok(EtherType::Ipv4) => {}
        _ => return Ok(xdp_action::XDP_PASS),
    }

    let ipv4hdr: *const Ipv4Hdr = unsafe { ptr_at(&ctx, EthHdr::LEN)? };
    let source = u32::from_be_bytes(unsafe { (*ipv4hdr).src_addr });

    // (3)
    let action = if block_ip(source) {
        xdp_action::XDP_DROP
    } else {
        xdp_action::XDP_PASS
    };
    info!(&ctx, "SRC: {:i}, ACTION: {}", source, action);

    Ok(action)
}
*/
