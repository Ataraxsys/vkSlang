//! Global layer state, keyed by loader dispatch key.
//!
//! Every dispatchable handle (VkInstance, VkPhysicalDevice, VkDevice, VkQueue,
//! VkCommandBuffer) starts with a pointer to the loader dispatch table. All
//! children of an instance/device share that pointer, so it is used as the map
//! key, exactly like vkBasalt's `GetKey()`.

use crate::loader::PfnSetDeviceLoaderData;
use crate::render::Runtime;
use ash::vk;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

pub type DispatchKey = usize;

/// # Safety
/// `handle` must be a valid dispatchable Vulkan handle.
pub unsafe fn dispatch_key<H: vk::Handle>(handle: H) -> DispatchKey {
    *(handle.as_raw() as usize as *const usize)
}

pub struct InstanceData {
    pub handle: vk::Instance,
    pub next_gipa: vk::PFN_vkGetInstanceProcAddr,
    /// Instance functions resolved through the next layer.
    pub fns: ash::Instance,
    pub surface_fn: ash::khr::surface::InstanceFn,
}

/// Serializes the application's queue and acquire calls with the pacer
/// thread, which presents on the application's own queue (often the only
/// graphics queue of the device). Free while the pacer is off: calls go
/// straight through, counted so the pacer can wait for the last of them
/// before it starts.
#[derive(Default)]
pub struct Gate {
    running: AtomicBool,
    outside: AtomicUsize,
    lock: Mutex<()>,
}

impl Gate {
    /// Runs one of the application's externally synchronized calls.
    pub fn pass<R>(&self, f: impl FnOnce() -> R) -> R {
        self.outside.fetch_add(1, Ordering::SeqCst);
        if !self.running.load(Ordering::SeqCst) {
            let r = f();
            self.outside.fetch_sub(1, Ordering::SeqCst);
            return r;
        }
        self.outside.fetch_sub(1, Ordering::SeqCst);
        let _held = self.hold();
        f()
    }

    /// `open` straight away while the pacer is off, else `closed`, which
    /// takes the lock itself (an acquire must not block while holding it).
    pub fn pass_or<R>(&self, open: impl FnOnce() -> R, closed: impl FnOnce() -> R) -> R {
        self.outside.fetch_add(1, Ordering::SeqCst);
        if !self.running.load(Ordering::SeqCst) {
            let r = open();
            self.outside.fetch_sub(1, Ordering::SeqCst);
            return r;
        }
        self.outside.fetch_sub(1, Ordering::SeqCst);
        closed()
    }

    /// The pacer starts (true) or stops. Returns whether it was running.
    pub fn set_running(&self, running: bool) -> bool {
        self.running.swap(running, Ordering::SeqCst)
    }

    /// The lock, once no call started before the pacer is still running
    /// outside it; `None` if one is, to be tried again shortly.
    pub fn try_hold(&self) -> Option<MutexGuard<'_, ()>> {
        let held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        (self.outside.load(Ordering::SeqCst) == 0).then_some(held)
    }

    /// The lock alone, for calls the application makes while the pacer runs.
    pub fn hold(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct DeviceData {
    pub handle: vk::Device,
    pub instance: Arc<InstanceData>,
    pub physical_device: vk::PhysicalDevice,
    pub next_gdpa: vk::PFN_vkGetDeviceProcAddr,
    /// Device functions resolved through the next layer (handed to librashader).
    pub fns: ash::Device,
    pub swapchain_fn: ash::khr::swapchain::DeviceFn,
    pub set_loader_data: PfnSetDeviceLoaderData,
    /// Graphics queue owned by the layer (fallback when presenting from a
    /// queue of another family).
    pub queue: vk::Queue,
    pub queue_family: u32,
    /// Queue families the application created queues in, plus the layer's.
    /// Swapchain images are shared between all of them.
    pub shared_families: Vec<u32>,
    /// Whether VK_KHR_swapchain_mutable_format was enabled on the device.
    pub mutable_format: bool,
    /// False when the preset is missing, the process is filtered out, or no
    /// graphics queue exists: every hook then forwards untouched.
    pub active: bool,
    /// VkQueue -> queue family, filled by vkGetDeviceQueue(2).
    pub queue_families: Mutex<HashMap<vk::Queue, u32>>,
    /// Command pool, frame ring, filter chain and swapchains.
    pub runtime: Mutex<Option<Runtime>>,
    /// Queue access shared with the pacer thread.
    pub gate: Gate,
    /// vkQueueSubmit2 and its KHR alias, as the next layer resolves them.
    pub submit2: Option<vk::PFN_vkQueueSubmit2>,
    pub submit2_khr: Option<vk::PFN_vkQueueSubmit2>,
}

pub static INSTANCES: LazyLock<Mutex<HashMap<DispatchKey, Arc<InstanceData>>>> = LazyLock::new(Default::default);
pub static DEVICES: LazyLock<Mutex<HashMap<DispatchKey, Arc<DeviceData>>>> = LazyLock::new(Default::default);

pub fn instance<H: vk::Handle>(handle: H) -> Option<Arc<InstanceData>> {
    let key = unsafe { dispatch_key(handle) };
    INSTANCES.lock().unwrap().get(&key).cloned()
}

pub fn device<H: vk::Handle>(handle: H) -> Option<Arc<DeviceData>> {
    let key = unsafe { dispatch_key(handle) };
    DEVICES.lock().unwrap().get(&key).cloned()
}

/// Resolves `name` through `gipa` and casts it to the requested PFN type.
///
/// # Safety
/// `F` must be the function pointer type matching `name`.
pub unsafe fn load_pfn<F>(
    gipa: vk::PFN_vkGetInstanceProcAddr,
    instance: vk::Instance,
    name: &std::ffi::CStr,
) -> Option<F> {
    debug_assert_eq!(size_of::<F>(), size_of::<usize>());
    gipa(instance, name.as_ptr()).map(|f| std::mem::transmute_copy(&f))
}
