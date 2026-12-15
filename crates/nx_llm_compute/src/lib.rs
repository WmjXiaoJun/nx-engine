//! P0 spike: compute on Bevy's shared RenderDevice.
//!
//! This crate proves the integration path for the future local LLM runtime:
//! a compute kernel (here an f32 GEMV micro-kernel) runs in Bevy's Render
//! World on the **same** `RenderDevice`/`RenderQueue` as the renderer. Work is
//! split into chunks submitted over multiple frames, results are copied to a
//! staging buffer and read back asynchronously through a channel into the
//! main world. No blocking on the main thread, no second device.
//!
//! This is deliberately a spike (unoptimized WGSL, f32 only, simple bounded
//! channel); the production runtime will add quantized kernels, KV cache,
//! prefill/decode scheduling, and wasm-compatible readback.

use bevy::{
    prelude::*,
    render::{
        renderer::{RenderDevice, RenderQueue},
        Render, RenderApp, RenderStartup,
    },
};
use crossbeam_channel::{Receiver, Sender};
use wgpu::util::DeviceExt;

const WORKGROUP_SIZE: u32 = 64;

const GEMV_SHADER: &str = r#"
struct Params {
    row_start: u32,
    row_count: u32,
    cols: u32,
    rows: u32,
};

@group(0) @binding(0) var<storage, read> weights: array<f32>;
@group(0) @binding(1) var<storage, read> vector: array<f32>;
@group(0) @binding(2) var<storage, read_write> output: array<f32>;
@group(0) @binding(3) var<uniform> params: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = params.row_start + gid.x;
    if (row < params.rows && gid.x < params.row_count) {
        var acc: f32 = 0.0;
        for (var c: u32 = 0u; c < params.cols; c = c + 1u) {
            acc = acc + weights[row * params.cols + c] * vector[c];
        }
        output[row] = acc;
    }
}
"#;

/// Deterministic weights shared by the GPU test and the CPU reference.
pub fn spike_weights(rows: u32, cols: u32) -> Vec<f32> {
    (0..rows * cols)
        .map(|index| ((index % 7) as f32 - 3.0) * 0.25)
        .collect()
}

/// Deterministic input vector shared by the GPU test and the CPU reference.
pub fn spike_vector(cols: u32) -> Vec<f32> {
    (0..cols).map(|index| index as f32 * 0.1 - 0.5).collect()
}

/// CPU reference for the GPU GEMV.
pub fn expected_gemv(weights: &[f32], vector: &[f32], rows: u32, cols: u32) -> Vec<f32> {
    (0..rows as usize)
        .map(|row| {
            let mut acc = 0.0f32;
            for col in 0..cols as usize {
                acc += weights[row * cols as usize + col] * vector[col];
            }
            acc
        })
        .collect()
}

/// Main-world receiver of the spike result.
#[derive(Resource)]
pub struct SpikeOutput(pub Receiver<Vec<f32>>);

#[derive(Resource)]
struct SpikeConfig {
    rows: u32,
    cols: u32,
    chunk_rows: u32,
    sender: Sender<Vec<f32>>,
}

#[derive(Resource)]
struct SpikeState {
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    params: wgpu::Buffer,
    output: wgpu::Buffer,
    staging: wgpu::Buffer,
    next_row: u32,
    rows: u32,
    cols: u32,
    chunk_rows: u32,
    map_receiver: Option<Receiver<Result<(), wgpu::BufferAsyncError>>>,
    readback_in_flight: bool,
    readback_sent: bool,
    sender: Sender<Vec<f32>>,
}

/// Adds the spike plugin. `rows` must be >= 1; work is dispatched in
/// `chunk_rows`-row chunks, one chunk per rendered frame.
pub struct NxGemmSpikePlugin {
    pub rows: u32,
    pub cols: u32,
    pub chunk_rows: u32,
}

impl NxGemmSpikePlugin {
    pub fn new(rows: u32, cols: u32, chunk_rows: u32) -> Self {
        Self {
            rows,
            cols,
            chunk_rows: chunk_rows.max(1),
        }
    }
}

impl Default for NxGemmSpikePlugin {
    fn default() -> Self {
        Self::new(8, 16, 2)
    }
}

impl Plugin for NxGemmSpikePlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = crossbeam_channel::bounded(4);
        app.insert_resource(SpikeOutput(receiver));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.insert_resource(SpikeConfig {
            rows: self.rows.max(1),
            cols: self.cols.max(1),
            chunk_rows: self.chunk_rows.max(1),
            sender,
        });
        render_app
            .add_systems(RenderStartup, setup_spike)
            .add_systems(Render, run_spike);
    }
}

fn setup_spike(
    mut commands: Commands,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    config: Res<SpikeConfig>,
) {
    let device_ref: &wgpu::Device = device.wgpu_device();
    let queue_ref: &wgpu::Queue = &queue;

    let shader = device_ref.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("nx_gemv_spike_shader"),
        source: wgpu::ShaderSource::Wgsl(GEMV_SHADER.into()),
    });

    let storage_read = |binding: u32| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let bind_group_layout = device_ref.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("nx_gemv_spike_layout"),
        entries: &[
            storage_read(0),
            storage_read(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pipeline_layout = device_ref.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("nx_gemv_spike_pipeline_layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });
    let pipeline = device_ref.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("nx_gemv_spike_pipeline"),
        layout: Some(&pipeline_layout),
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    let weights_data = spike_weights(config.rows, config.cols);
    let vector_data = spike_vector(config.cols);
    let weights = device_ref.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("nx_gemv_weights"),
        contents: bytemuck::cast_slice(&weights_data),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let vector = device_ref.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("nx_gemv_vector"),
        contents: bytemuck::cast_slice(&vector_data),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let output = device_ref.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nx_gemv_output"),
        size: config.rows as u64 * 4,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let params = device_ref.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nx_gemv_params"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let params_data: [u32; 4] = [0, 0, config.cols, config.rows];
    queue_ref.write_buffer(&params, 0, bytemuck::cast_slice(&params_data));
    let staging = device_ref.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nx_gemv_staging"),
        size: config.rows as u64 * 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let bind_group = device_ref.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nx_gemv_spike_bind_group"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: weights.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: vector.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: params.as_entire_binding(),
            },
        ],
    });

    commands.insert_resource(SpikeState {
        pipeline,
        bind_group,
        params,
        output,
        staging,
        next_row: 0,
        rows: config.rows,
        cols: config.cols,
        chunk_rows: config.chunk_rows,
        map_receiver: None,
        readback_in_flight: false,
        readback_sent: false,
        sender: config.sender.clone(),
    });
}

fn run_spike(device: Res<RenderDevice>, queue: Res<RenderQueue>, mut state: ResMut<SpikeState>) {
    let device_ref: &wgpu::Device = device.wgpu_device();
    let queue_ref: &wgpu::Queue = &queue;

    if state.next_row < state.rows {
        // Dispatch one chunk (one frame worth of work).
        let row_start = state.next_row;
        let row_count = state.chunk_rows.min(state.rows - row_start);
        let params_data: [u32; 4] = [row_start, row_count, state.cols, state.rows];
        queue_ref.write_buffer(&state.params, 0, bytemuck::cast_slice(&params_data));

        let mut encoder = device_ref.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nx_gemv_spike_encoder"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("nx_gemv_spike_chunk"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&state.pipeline);
            pass.set_bind_group(0, &state.bind_group, &[]);
            pass.dispatch_workgroups(row_count.div_ceil(WORKGROUP_SIZE), 1, 1);
        }
        queue_ref.submit(std::iter::once(encoder.finish()));
        state.next_row += row_count;
        return;
    }

    if !state.readback_in_flight && !state.readback_sent {
        // All chunks issued: copy the result and start an async map.
        let mut encoder = device_ref.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nx_gemv_spike_readback_encoder"),
        });
        encoder.copy_buffer_to_buffer(&state.output, 0, &state.staging, 0, state.rows as u64 * 4);
        queue_ref.submit(std::iter::once(encoder.finish()));

        let slice = state.staging.slice(..);
        let (sender, receiver) = crossbeam_channel::bounded(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        state.map_receiver = Some(receiver);
        state.readback_in_flight = true;
        let _ = device_ref.poll(wgpu::PollType::Poll);
        return;
    }

    if state.readback_in_flight {
        let _ = device_ref.poll(wgpu::PollType::Poll);
        if let Some(receiver) = state.map_receiver.take() {
            match receiver.try_recv() {
                Ok(Ok(())) => {
                    let slice = state.staging.slice(..);
                    match slice.get_mapped_range() {
                        Ok(mapped) => {
                            let values: Vec<f32> = bytemuck::cast_slice(&mapped).to_vec();
                            drop(mapped);
                            state.staging.unmap();
                            let _ = state.sender.send(values);
                            state.readback_in_flight = false;
                            state.readback_sent = true;
                        }
                        Err(error) => {
                            error!("nx_llm_compute: failed to map staging buffer: {error}");
                            state.readback_in_flight = false;
                            state.readback_sent = true;
                        }
                    }
                }
                Ok(Err(error)) => {
                    error!("nx_llm_compute: buffer map failed: {error}");
                    state.readback_in_flight = false;
                    state.readback_sent = true;
                }
                Err(_) => {
                    // Not ready yet; keep the receiver for the next frame.
                    state.map_receiver = Some(receiver);
                }
            }
        }
    }
}
