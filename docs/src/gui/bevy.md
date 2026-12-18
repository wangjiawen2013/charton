# Integrating Charton with Bevy (Decoupled Architecture)

Bevy and Charton may depend on different `wgpu` versions, and `wgpu::Device`
types from different versions cannot be shared. `WgpuRenderer` avoids that
coupling: it renders offscreen with Charton's own device, reads the pixels back
as a `Vec<u8>`, and Bevy uploads them as a normal image asset.

## Cargo Dependencies

In your host Bevy project, you only need the core `bevy` library and `charton` with the `wgpu` and `png` feature enabled. Because the rendering is completely decoupled, you do not need to manually import `wgpu` or `pollster` here.

```toml
[package]
name = "bevy"
version = "0.1.0"
edition = "2024"

[dependencies]
charton = { version = "0.9", features = ["wgpu", "png"] }
bevy = "0.18"
```

## Step-by-Step Architecture Breakdown

The integration has four steps:

### Step 1: Initialize the Host App (App Config)

Configure the Bevy plugins and run the chart setup once in `Startup`. The window
resolution uses an integer `(800, 600)` tuple.

### Step 2: Headless Chart Generation (Phase 1: Charton Domain)

`WgpuRenderer` renders the chart to an offscreen texture, composites text on the
CPU and returns premultiplied RGBA pixels. It needs no window.

### Step 3: The Asset Handshake (Phase 2: Memory Bridge)

Wrap the pixels in a Bevy `Image` with `TextureFormat::Rgba8UnormSrgb`,
register it with `images.add(...)`, and keep the returned `Handle<Image>`.

### Step 4: Modern Component Spawning (Phase 3: Bevy Domain)

Spawn a `Camera2d` and a `Sprite::from_image(texture_handle)`; Bevy supplies the
required transform and visibility components.

## The Complete Implementation

Complete example:

```rust
use bevy::prelude::*;
use bevy::asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::core_pipeline::tonemapping::Tonemapping;
use charton::prelude::*;
use charton::render::WgpuRenderer;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Charton Bevy 0.18 Decoupled Example".into(),
                resolution: (800, 600).into(), // Strictly requires a (u32, u32) integer tuple
                ..default()
            }),
            ..default()
        }))
        .add_systems(Startup, setup)
        .run();
}

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
) {
    // 1. Initialize 2D Camera
    commands.spawn((
        Camera2d,
        Tonemapping::None, 
    ));

    // Render the chart offscreen to RGBA bytes.
    let mut charton_renderer = WgpuRenderer::new();

    let ds = load_dataset("mtcars").unwrap();
    let chart = Chart::build(&ds)
        .unwrap()
        .mark_point()
        .unwrap()
        .encode((
            alt::x("wt"),
            alt::y("mpg"),
            alt::color("gear").with_scale(Scale::Discrete),
        ))
        .unwrap()
        .configure_theme(|t| t.with_label_size(20.0).with_tick_label_size(18.0))
        .with_size(800, 600);

    let pixels = charton_renderer.render(&chart, 800, 600, 1.0).unwrap();

    let size = Extent3d {
        width: 800,
        height: 600,
        depth_or_array_layers: 1,
    };

    // Construct an Image asset recognized by Bevy
    let chart_image = Image::new(
        size,
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb, 
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );

    // Store the image into Bevy's asset pipeline and acquire the unique handle
    let texture_handle = images.add(chart_image);

    // 2. Render the Sprite (SpriteBundle is deprecated; Required Components handles the rest)
    commands.spawn(Sprite::from_image(texture_handle));
}
```

## Architectural Takeaways

**Performance Strategy: The One-Shot Rule**

Render charts in `Startup` or when the data changes. `render()` waits for a
GPU→CPU readback and composites text on the CPU, so calling it every update
would block the frame. Treat the result as a cached asset; for live animation,
use `render_to_surface` with a host-owned `WgpuBackend`.