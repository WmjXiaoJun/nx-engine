//! `nx_compute_spike` — run the GEMV spike on Bevy's RenderDevice (no window)
//! and verify its output against the CPU reference.

use std::process::ExitCode;
use std::time::Duration;

use bevy::{
    prelude::*,
    render::{renderer::RenderDevice, RenderPlugin},
};
use nx_llm_compute::{
    expected_gemv, spike_vector, spike_weights, NxGemmSpikePlugin, SpikeOutput,
};

fn main() -> ExitCode {
    let rows: u32 = 8;
    let cols: u32 = 16;
    let chunk_rows: u32 = 2;

    let weights = spike_weights(rows, cols);
    let vector = spike_vector(cols);
    let expected = expected_gemv(&weights, &vector, rows, cols);

    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            }),
    )
    .add_plugins(NxGemmSpikePlugin::new(rows, cols, chunk_rows));
    app.finish();
    app.cleanup();

    let mut sub_apps = std::mem::take(app.sub_apps_mut());
    let mut received = None;
    let mut frames = 0u32;
    for frame in 0..240u32 {
        sub_apps.update();
        frames = frame + 1;
        if let Some(device) = sub_apps.main.world().get_resource::<RenderDevice>() {
            let _ = device.wgpu_device().poll(wgpu::PollType::Poll);
        }
        let maybe = sub_apps
            .main
            .world()
            .resource::<SpikeOutput>()
            .0
            .try_recv();
        if let Ok(values) = maybe {
            received = Some(values);
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }

    let Some(values) = received else {
        eprintln!("spike timed out after {frames} frames without a readback");
        return ExitCode::from(4);
    };

    let max_error = values
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    let pass = values.len() == expected.len() && max_error < 1e-4;
    println!(
        "gemv spike: {} rows x {} cols, chunk {} rows/frame, finished in {} frames",
        rows, cols, chunk_rows, frames
    );
    println!("gpu:      {values:?}");
    println!("expected: {expected:?}");
    println!("max abs error: {max_error:e}, pass: {pass}");
    if pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
