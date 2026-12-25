//! Hardware handles stay on the calling thread. libhackrf owns transfer
//! memory until the callback returns. Copy only the valid signed IQ bytes.
use crate::{STOP, config::Config};
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{CString, c_char, c_int, c_void},
    fs::File,
    io::Read,
    ptr,
    sync::{
        atomic::Ordering,
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};
const BLOCK: usize = 262144;

pub fn run(cfg: &Config, mut consume: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    match cfg.device.as_str() {
        "file" => {
            let mut input = File::open(&cfg.playback_location).context("opening IQ replay")?;
            let mut buf = vec![0; BLOCK];
            let start = Instant::now();
            let mut total = 0u64;
            while !STOP.load(Ordering::Relaxed) {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                let deadline =
                    start + Duration::from_secs_f64(total as f64 / (2. * cfg.sample_rate as f64));
                thread::sleep(deadline.saturating_duration_since(Instant::now()));
                consume(&buf[..n & !1])?;
            }
            eprintln!("IQ replay complete");
            Ok(())
        }
        "rtlsdr" => rtl(cfg, consume),
        _ => hackrf(cfg, consume),
    }
}

type Device = *mut c_void;
#[repr(C)]
struct Transfer {
    device: Device,
    buffer: *const u8,
    buffer_length: c_int,
    valid_length: c_int,
    rx_ctx: *mut c_void,
    tx_ctx: *mut c_void,
}
#[link(name = "hackrf")]
unsafe extern "C" {
    fn hackrf_init() -> c_int;
    fn hackrf_exit() -> c_int;
    fn hackrf_open_by_serial(serial: *const c_char, dev: *mut Device) -> c_int;
    fn hackrf_close(dev: Device) -> c_int;
    fn hackrf_set_freq(dev: Device, hz: u64) -> c_int;
    fn hackrf_set_sample_rate_manual(dev: Device, rate: u32, divisor: u32) -> c_int;
    fn hackrf_set_vga_gain(dev: Device, gain: u32) -> c_int;
    fn hackrf_set_lna_gain(dev: Device, gain: u32) -> c_int;
    fn hackrf_set_baseband_filter_bandwidth(dev: Device, rate: u32) -> c_int;
    fn hackrf_set_amp_enable(dev: Device, on: u8) -> c_int;
    fn hackrf_start_rx(
        dev: Device,
        callback: unsafe extern "C" fn(*const Transfer) -> c_int,
        ctx: *mut c_void,
    ) -> c_int;
    fn hackrf_stop_rx(dev: Device) -> c_int;
}
struct HackRf {
    dev: Device,
    running: bool,
}
impl Drop for HackRf {
    fn drop(&mut self) {
        unsafe {
            if self.running {
                hackrf_stop_rx(self.dev);
            }
            if !self.dev.is_null() {
                hackrf_close(self.dev);
            }
            hackrf_exit();
        }
    }
}
struct Queue {
    sender: SyncSender<Vec<u8>>,
    overrun: AtomicBool,
}
use std::sync::atomic::AtomicBool;
unsafe extern "C" fn receive(transfer: *const Transfer) -> c_int {
    // SAFETY: the device is stopped and joined before Queue is dropped.
    let t = unsafe { &*transfer };
    if t.valid_length <= 0 {
        return 0;
    }
    if t.valid_length > t.buffer_length {
        return -1;
    }
    let q = unsafe { &*(t.rx_ctx as *const Queue) };
    let data = unsafe { std::slice::from_raw_parts(t.buffer, t.valid_length as usize) };
    match q.sender.try_send(data.to_vec()) {
        Ok(()) => 0,
        Err(TrySendError::Full(_)) => {
            q.overrun.store(true, Ordering::Release);
            -1
        }
        Err(TrySendError::Disconnected(_)) => -1,
    }
}
fn check(op: &str, status: c_int) -> Result<()> {
    ensure!(status == 0, "{op} failed with device status {status}");
    Ok(())
}
fn hackrf(cfg: &Config, mut consume: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let serial = CString::new(cfg.hackrf_serial.as_str())?;
    let serial_ptr = if cfg.hackrf_serial.is_empty() {
        ptr::null()
    } else {
        serial.as_ptr()
    };
    let (sender, rx) = mpsc::sync_channel(16);
    let q = Box::new(Queue {
        sender,
        overrun: AtomicBool::new(false),
    });
    unsafe {
        check("HackRF init", hackrf_init())?;
    }
    let mut handle = HackRf {
        dev: ptr::null_mut(),
        running: false,
    };
    unsafe {
        check(
            "HackRF open",
            hackrf_open_by_serial(serial_ptr, &mut handle.dev),
        )?;
        let dev = handle.dev;
        check("frequency", hackrf_set_freq(dev, cfg.center_freq as u64))?;
        check(
            "sample rate",
            hackrf_set_sample_rate_manual(dev, cfg.sample_rate * 2, 2),
        )?;
        if cfg.vga_gain != 0 {
            check("VGA", hackrf_set_vga_gain(dev, cfg.vga_gain))?;
        }
        check(
            "LNA",
            hackrf_set_lna_gain(dev, if cfg.lna_gain == 0 { 32 } else { cfg.lna_gain }),
        )?;
        check(
            "filter",
            hackrf_set_baseband_filter_bandwidth(
                dev,
                cfg.hackrf_filter_bandwidth.unwrap_or(cfg.sample_rate),
            ),
        )?;
        check(
            "amp",
            hackrf_set_amp_enable(dev, cfg.rf_amp_enabled.unwrap_or(true) as u8),
        )?;
        check(
            "HackRF start",
            hackrf_start_rx(dev, receive, ptr::from_ref(&*q).cast_mut().cast()),
        )?;
        handle.running = true;
    }
    let mut last = Instant::now();
    while !STOP.load(Ordering::Relaxed) {
        if q.overrun.load(Ordering::Acquire) {
            bail!("HackRF input queue overrun")
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(data) => {
                last = Instant::now();
                consume(&data)?;
            }
            Err(_) if last.elapsed() >= Duration::from_secs(5) => {
                bail!("HackRF stalled for five seconds")
            }
            Err(_) => (),
        }
    }
    Ok(())
}

#[link(name = "rtlsdr")]
unsafe extern "C" {
    fn rtlsdr_open(dev: *mut Device, index: u32) -> c_int;
    fn rtlsdr_close(dev: Device) -> c_int;
    fn rtlsdr_set_center_freq(dev: Device, hz: u32) -> c_int;
    fn rtlsdr_set_sample_rate(dev: Device, hz: u32) -> c_int;
    fn rtlsdr_reset_buffer(dev: Device) -> c_int;
    fn rtlsdr_read_sync(dev: Device, buf: *mut u8, len: c_int, n: *mut c_int) -> c_int;
}
struct Rtl(Device);
impl Drop for Rtl {
    fn drop(&mut self) {
        unsafe {
            rtlsdr_close(self.0);
        }
    }
}
fn rtl(cfg: &Config, mut consume: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut dev = ptr::null_mut();
    unsafe {
        check(
            "RTL-SDR open",
            rtlsdr_open(&mut dev, cfg.rtlsdr_device_index),
        )?;
    }
    let _handle = Rtl(dev);
    unsafe {
        check(
            "RTL frequency",
            rtlsdr_set_center_freq(dev, cfg.center_freq.try_into()?),
        )?;
        check(
            "RTL sample rate",
            rtlsdr_set_sample_rate(dev, cfg.sample_rate),
        )?;
        check("RTL reset", rtlsdr_reset_buffer(dev))?;
    }
    let mut buf = vec![0; 32768];
    while !STOP.load(Ordering::Relaxed) {
        let mut n = 0;
        unsafe {
            check(
                "RTL read",
                rtlsdr_read_sync(dev, buf.as_mut_ptr(), buf.len() as c_int, &mut n),
            )?;
        }
        let iq = &mut buf[..n as usize];
        for byte in iq.iter_mut() {
            *byte ^= 128;
        }
        consume(iq)?;
    }
    Ok(())
}
