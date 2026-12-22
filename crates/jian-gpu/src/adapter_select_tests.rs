use super::{screen_matched_index, AdapterProbe, MESA_VENDOR};
use wgpu::{Backend, DeviceType};

const INTEL: u32 = 0x8086;
const NVIDIA: u32 = 0x10de;
const AMD: u32 = 0x1002;

#[test]
fn dx12_compiler_is_scoped_to_the_requesting_context() {
    use wgpu::{Backends, Dx12Compiler};

    let options = crate::GpuContextOptions::from(crate::GpuConfig::headless());
    let compiler = |backends, choice| {
        super::instance_descriptor(backends, None, choice)
            .backend_options
            .dx12
            .shader_compiler
    };
    assert!(matches!(
        compiler(Backends::DX12, &options.dx12_compiler),
        Dx12Compiler::Auto
    ));
    assert!(matches!(
        compiler(Backends::DX12 | Backends::VULKAN, &Dx12Compiler::Fxc),
        Dx12Compiler::Fxc
    ));
    assert!(matches!(
        compiler(Backends::VULKAN, &Dx12Compiler::Fxc),
        Dx12Compiler::Auto
    ));
}

fn probe(backend: Backend, vendor: u32, device_type: DeviceType) -> AdapterProbe {
    AdapterProbe {
        backend,
        vendor,
        device_type,
    }
}

#[test]
fn hybrid_laptop_without_intel_vulkan_renders_on_the_screen_gl_adapter() {
    // openpencil#307: the only Vulkan ICD is NVIDIA, the X screen is Intel.
    let adapters = [
        probe(Backend::Vulkan, NVIDIA, DeviceType::DiscreteGpu),
        probe(Backend::Gl, INTEL, DeviceType::IntegratedGpu),
    ];
    assert_eq!(screen_matched_index(&adapters), Some(1));
}

#[test]
fn hybrid_laptop_with_intel_vulkan_prefers_the_screen_vendor_vulkan() {
    let adapters = [
        probe(Backend::Vulkan, NVIDIA, DeviceType::DiscreteGpu),
        probe(Backend::Vulkan, INTEL, DeviceType::IntegratedGpu),
        probe(Backend::Gl, INTEL, DeviceType::IntegratedGpu),
    ];
    assert_eq!(screen_matched_index(&adapters), Some(1));
}

#[test]
fn nvidia_owned_screen_keeps_the_nvidia_vulkan_adapter() {
    // PRIME "performance" mode or a desktop with the dGPU driving the screen.
    let adapters = [
        probe(Backend::Vulkan, INTEL, DeviceType::IntegratedGpu),
        probe(Backend::Vulkan, NVIDIA, DeviceType::DiscreteGpu),
        probe(Backend::Gl, NVIDIA, DeviceType::Other),
    ];
    assert_eq!(screen_matched_index(&adapters), Some(1));
}

#[test]
fn same_vendor_pair_follows_the_integrated_screen() {
    let adapters = [
        probe(Backend::Vulkan, AMD, DeviceType::DiscreteGpu),
        probe(Backend::Vulkan, AMD, DeviceType::IntegratedGpu),
        probe(Backend::Gl, AMD, DeviceType::IntegratedGpu),
    ];
    assert_eq!(screen_matched_index(&adapters), Some(1));
}

#[test]
fn software_cpu_vulkan_never_matches_the_screen() {
    let adapters = [
        probe(Backend::Vulkan, INTEL, DeviceType::Cpu),
        probe(Backend::Gl, INTEL, DeviceType::IntegratedGpu),
    ];
    assert_eq!(screen_matched_index(&adapters), Some(1));
}

#[test]
fn no_vendor_signal_defers_to_power_preference() {
    // llvmpipe screen, nouveau's "Mesa"/unknown vendor, or no GL adapter.
    assert_eq!(
        screen_matched_index(&[
            probe(Backend::Vulkan, NVIDIA, DeviceType::DiscreteGpu),
            probe(Backend::Gl, MESA_VENDOR, DeviceType::Cpu),
        ]),
        None
    );
    assert_eq!(
        screen_matched_index(&[
            probe(Backend::Vulkan, NVIDIA, DeviceType::DiscreteGpu),
            probe(Backend::Gl, 0, DeviceType::Other),
        ]),
        None
    );
    assert_eq!(
        screen_matched_index(&[probe(Backend::Vulkan, NVIDIA, DeviceType::DiscreteGpu)]),
        None
    );
}

#[test]
fn instances_skip_indirect_call_validation() {
    // openpencil#314: wgpu-core builds its indirect-validation pipelines in
    // `request_device` and reports any failure as "Parent device is lost".
    let flags = super::instance_flags();
    assert!(!flags.contains(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL));
    // Everything else wgpu would enable for this build type is kept.
    let expected = wgpu::InstanceFlags::default() - wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL;
    assert_eq!(flags, expected);
}
