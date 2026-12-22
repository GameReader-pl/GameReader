#![allow(unsafe_code)]

use parking_lot::{Mutex, MutexGuard};
use windows::core::{Interface, Result};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::{E_FAIL, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;

#[derive(Debug)]
pub(crate) struct D3dDevice {
    device: ID3D11Device,
    context: Mutex<ID3D11DeviceContext>,
}

impl D3dDevice {
    pub(crate) fn new_default() -> Result<Self> {
        Self::create(None)
    }

    pub(crate) fn new_for_adapter(adapter: &IDXGIAdapter) -> Result<Self> {
        Self::create(Some(adapter))
    }

    fn create(adapter: Option<&IDXGIAdapter>) -> Result<Self> {
        let mut device = None;
        let mut context = None;
        let driver_type = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        // SAFETY: output pointers are valid for the call and returned COM interfaces own their references.
        unsafe {
            D3D11CreateDevice(
                adapter,
                driver_type,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.ok_or_else(|| {
            windows::core::Error::new(E_FAIL, "D3D11CreateDevice returned no device")
        })?;
        let context = match context {
            Some(context) => context,
            None => {
                // SAFETY: the device was successfully created and owns an immediate context.
                unsafe { device.GetImmediateContext()? }
            }
        };
        Ok(Self {
            device,
            context: Mutex::new(context),
        })
    }

    pub(crate) fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub(crate) fn context(&self) -> MutexGuard<'_, ID3D11DeviceContext> {
        self.context.lock()
    }

    pub(crate) fn winrt(&self) -> Result<IDirect3DDevice> {
        let dxgi_device: IDXGIDevice = self.device.cast()?;
        // SAFETY: `dxgi_device` is a live D3D11-backed DXGI device.
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)? };
        inspectable.cast()
    }

    pub(crate) fn is_lost(&self) -> bool {
        // SAFETY: querying removal state does not mutate or outlive the device.
        unsafe { self.device.GetDeviceRemovedReason().is_err() }
    }
}
