#![no_std]
#![no_main]

use aya_ebpf::maps::Array as BpfArray;
use aya_ebpf::maps::XskMap as BpfXskMap;
use aya_ebpf::{bindings::xdp_action, programs::XdpContext};
use core::{mem, panic, ptr};
use network_types::{eth, ip};

#[panic_handler]
fn panic(_: &panic::PanicInfo) -> ! {
    loop {}
}

// Keep the arrays size equal to the most common cache line size, for now
#[aya_ebpf::macros::map]
static ORIGINS_IPV4: BpfArray<[u32; 16]> = BpfArray::with_max_entries(1, 0);
#[aya_ebpf::macros::map]
static ORIGINS_IPV6: BpfArray<[u128; 4]> = BpfArray::with_max_entries(1, 0);
#[aya_ebpf::macros::map]
static RX_SOCKS: BpfXskMap = BpfXskMap::with_max_entries(128, 0);

#[aya_ebpf::macros::xdp]
pub fn xdp_redirect(ctx: XdpContext) -> u32 {
    let ethhdr: *const eth::EthHdr = ptr_at(&ctx, 0);
    if ethhdr.is_null() {
        return xdp_action::XDP_PASS;
    }
    match unsafe { *ethhdr }.ether_type() {
        Ok(eth::EtherType::Ipv4) => {
            let iphdr: *const ip::Ipv4Hdr = ptr_at(&ctx, eth::EthHdr::LEN);
            if iphdr.is_null() || !contains(&ORIGINS_IPV4, unsafe { *iphdr }.src_addr().to_bits()) {
                return xdp_action::XDP_PASS;
            }
        }
        Ok(eth::EtherType::Ipv6) => {
            let iphdr: *const ip::Ipv6Hdr = ptr_at(&ctx, eth::EthHdr::LEN);
            if iphdr.is_null() || !contains(&ORIGINS_IPV6, unsafe { *iphdr }.src_addr().to_bits()) {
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
    let addr = beg + offset;
    if addr + mem::size_of::<T>() > end {
        return ptr::null();
    }
    // Checking the offset/addr for correct alignment confuses
    // the verifier because it thinks that we mask the returned address
    // and rejects the program. Thus the below check is not present.
    // if addr % mem::align_of::<T>() != 0 {
    //     return ptr::null();
    // }
    addr as *const T
}

#[inline(always)]
fn contains<T: PartialEq, const N: usize>(arr: &BpfArray<[T; N]>, num: T) -> bool {
    if let Some(arr) = arr.get(0) {
        for i in 0..arr.len() {
            if arr[i] == num {
                return true;
            }
        }
    }
    false
}
