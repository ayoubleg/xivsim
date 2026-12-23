use bevy::{ecs::system::NonSendMarker, prelude::*, window::WindowCreated, winit::WINIT_WINDOWS};
#[cfg(windows)]
use winit::{platform::windows::{IconExtWindows, WindowExtWindows}, window::Icon};

pub struct WindowIcon;

#[cfg(target_os = "linux")]
fn linux_icon() -> Option<winit::window::Icon> {
    use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
    let image = Image::from_buffer(
        include_bytes!("../xivsim.png"),
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::default(),
        default(),
    ).ok()?;
    let size = image.size();
    winit::window::Icon::from_rgba(image.data?, size.x, size.y).ok()
}

impl Plugin for WindowIcon {
    fn build(&self, app: &mut App) {
        app.add_systems(First, set_icon);
    }
}

fn set_icon(mut created: MessageReader<WindowCreated>, _main_thread: NonSendMarker) {
    for event in created.read() {
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(event.window) else { return };
            // Same icon group as Explorer. Windows selects the appropriate bitmap for each size.
            #[cfg(windows)]
            if let Ok(icon) = Icon::from_resource(1, None) {
                window.set_taskbar_icon(Some(icon));
            }
            #[cfg(target_os = "linux")]
            window.set_window_icon(linux_icon());
            #[cfg(windows)]
            if let Ok(icon) = Icon::from_resource(1, Some((16, 16).into())) {
                window.set_window_icon(Some(icon));
            }
        });
    }
}
