//! The per-block reductions of `visionclaw_unified.cu` keep every slot at any block width.
//!
//! Halving the width drops the last slot whenever it is odd, so a width that is not a power of two
//! lost part of the graph. The host picks the width from the node count or from
//! `VISIONCLAW_BLOCK_SIZE` (multiples of 32), so all of them have to be right. The values are
//! small whole numbers: their float sums are exact in any order and compare with `==`.

use cust::launch;
use cust::memory::{CopyDestination, DeviceBuffer, DeviceCopy, DevicePointer};
use cust::module::Module;
use cust::stream::{Stream, StreamFlags};
use visionclaw_gpu::ptx_loader::{load_ptx_module_sync, PTXModule};

struct Gpu {
    module: Module,
    stream: Stream,
    _ctx: cust::context::Context,
}

fn gpu(test: &str) -> Option<Gpu> {
    let ctx = visionclaw_gpu::test_device::context(test)?;
    let ptx = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("PTX");
    Some(Gpu {
        module: Module::from_ptx(&ptx, &[]).expect("module"),
        stream: Stream::new(StreamFlags::NON_BLOCKING, None).expect("stream"),
        _ctx: ctx,
    })
}

fn read<T: DeviceCopy + Default + Clone>(gpu: &Gpu, buf: &DeviceBuffer<T>) -> Vec<T> {
    gpu.stream.synchronize().expect("sync");
    let mut v = vec![T::default(); buf.len()];
    buf.copy_to(&mut v).expect("read");
    v
}

fn up<T: DeviceCopy>(v: &[T]) -> DeviceBuffer<T> {
    let buf = DeviceBuffer::from_slice(v).expect("upload");
    cust::context::CurrentContext::synchronize().expect("sync");
    buf
}

/// Every multiple of 32 the setting accepts, and widths with odd halves at each level.
fn widths() -> Vec<u32> {
    let mut w: Vec<u32> = (1..=32).map(|k| k * 32).collect();
    w.extend([1, 2, 3, 5, 7, 12, 31, 33, 100, 255, 257, 1000, 1023]);
    w
}

fn report(what: &str, wrong: &[String]) {
    assert!(
        wrong.is_empty(),
        "{what}: {} wrong, first: {}",
        wrong.len(),
        wrong[..wrong.len().min(4)].join("; ")
    );
}

/// The final reduction, as the host launches it: one thread per partial sum, at most 256.
#[test]
#[ignore = "needs CUDA device"]
fn the_stability_check_sums_every_block_and_sees_every_constraint_force() {
    let Some(gpu) = gpu("stability reduction") else {
        return;
    };
    let kernel = gpu
        .module
        .get_function("check_system_stability_kernel")
        .expect("kernel");
    let stream = &gpu.stream;
    let mut wrong = Vec::new();
    for blocks in (1..=300).chain([511, 512, 513, 777, 1000, 4096, 5001]) {
        let partial: Vec<f32> = (0..blocks).map(|i| (i % 13 + 1) as f32).collect();
        let want: f32 = partial.iter().sum();
        let width = (blocks as u32).min(256);
        let (partial, active) = (up(&partial), up(&[blocks]));
        let (skip, energy) = (up(&[-1i32]), up(&[-1f32]));
        // The one taut node sits in the last thread's slot; the energy alone would say "at rest".
        let mut taut = vec![0f32; width as usize];
        taut[width as usize - 1] = 5.0;
        let taut = up(&taut);
        // SAFETY: `partial` holds `blocks` values and `taut` `width`, as the two counts say.
        unsafe {
            launch!(kernel<<<1, width, width * 8, stream>>>(
                partial.as_device_ptr(), active.as_device_ptr(), skip.as_device_ptr(),
                energy.as_device_ptr(), blocks, width as i32, 1.0e9f32, 1i32,
                taut.as_device_ptr(), 1.0f32
            ))
            .expect("launch");
        }
        let (got, skip) = (read(&gpu, &energy)[0], read(&gpu, &skip)[0]);
        if got != want || skip != 0 {
            wrong.push(format!(
                "{blocks} blocks: energy {got} of {want}, skip {skip}"
            ));
        }
    }
    report("stability check", &wrong);
}

#[test]
#[ignore = "needs CUDA device"]
fn the_kinetic_energy_keeps_every_node_at_any_block_width() {
    let Some(gpu) = gpu("energy reduction") else {
        return;
    };
    const N: usize = 3001;
    let kernel = gpu
        .module
        .get_function("calculate_kinetic_energy_kernel")
        .expect("kernel");
    let stream = &gpu.stream;
    let speed: Vec<f32> = (0..N).map(|i| (2 * (i % 5)) as f32).collect();
    let node = |i: usize| 0.5 * speed[i] * speed[i];
    let moving = speed.iter().filter(|v| **v > 0.0).count() as i32;
    let (vx, zero) = (up(&speed), up(&[0f32; N]));
    let mut wrong = Vec::new();
    for width in widths() {
        let blocks = (N as u32).div_ceil(width);
        let partial = up(&vec![-1f32; blocks as usize]);
        let active = up(&[0i32]);
        // SAFETY: the node buffers hold N values and `partial` one per block.
        unsafe {
            launch!(kernel<<<blocks, width, width * 8, stream>>>(
                vx.as_device_ptr(), zero.as_device_ptr(), zero.as_device_ptr(),
                DevicePointer::<f32>::null(), partial.as_device_ptr(), active.as_device_ptr(),
                N as i32, 0.5f32
            ))
            .expect("launch");
        }
        let (got, active) = (read(&gpu, &partial), read(&gpu, &active)[0]);
        let want: Vec<f32> = (0..N)
            .step_by(width as usize)
            .map(|b| (b..N.min(b + width as usize)).map(node).sum())
            .collect();
        if got != want || active != moving {
            wrong.push(format!(
                "width {width}: energy {} of {}, moving {active} of {moving}",
                got.iter().sum::<f32>(),
                want.iter().sum::<f32>()
            ));
        }
    }
    report("kinetic energy", &wrong);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Aabb {
    min: [f32; 3],
    max: [f32; 3],
}
// SAFETY: `repr(C)`, six floats, no padding and no pointers.
unsafe impl DeviceCopy for Aabb {}

/// The outermost node is put in each slot in turn that halving would drop: the last ones.
#[test]
#[ignore = "needs CUDA device"]
fn the_bounding_box_covers_every_node_at_any_block_width() {
    let Some(gpu) = gpu("box reduction") else {
        return;
    };
    let kernel = gpu
        .module
        .get_function("compute_aabb_reduction_kernel")
        .expect("kernel");
    let stream = &gpu.stream;
    let mut wrong = Vec::new();
    for width in widths() {
        let n = width as usize;
        // Rising, so each axis has its largest value in the last slot and its smallest in the first.
        let rising: Vec<f32> = (0..n).map(|i| i as f32).collect();
        let falling: Vec<f32> = rising.iter().map(|v| -v).collect();
        let (up_axis, down_axis) = (up(&rising), up(&falling));
        let out = up(&[Aabb::default()]);
        // SAFETY: the axes hold n values and one block writes one box.
        unsafe {
            launch!(kernel<<<1, width, width * 24, stream>>>(
                up_axis.as_device_ptr(), down_axis.as_device_ptr(), up_axis.as_device_ptr(),
                DevicePointer::<f32>::null(), out.as_device_ptr(), n as i32
            ))
            .expect("launch");
        }
        let (got, far) = (read(&gpu, &out)[0], (n - 1) as f32);
        // -0.0 == 0.0, so width 1 compares like the others.
        let want = Aabb {
            min: [0.0, -far, 0.0],
            max: [far, 0.0, far],
        };
        if got != want {
            wrong.push(format!("width {width}: {got:?}"));
        }
    }
    report("bounding box", &wrong);
}
