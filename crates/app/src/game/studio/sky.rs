use super::LocalFiles;
use bevy::log::warn;
use std::sync::Arc;
use xivsim_render::bg::{cloud, GameFiles};
use xivsim_render::frame::{CloudSource, EnvTone, SkySource};

/// Load the volume named by the local ENVB entry and the cloud textures of its sampled key.
pub(super) async fn load(
    files: &LocalFiles,
    env: &EnvTone,
    sky_id: Option<u32>,
    time: f32,
) -> (Option<SkySource>, Option<CloudSource>) {
    let sky = if let Some(id) = sky_id.filter(|&id| id != 0) {
        let path = format!("bgcommon/nature/sky/texture/sky_{id:03}.tex");
        match files.read(&path).await {
            Ok(bytes) => Some(SkySource {
                id,
                bytes: Arc::new(bytes),
                hour: Some(time.rem_euclid(86_400.0) / 3600.0),
            }),
            Err(error) => {
                warn!("XIVSIM_CREATOR sky {path}: {error}");
                None
            }
        }
    } else {
        None
    };

    let Some(key) = env.cloud else {
        return (sky, None);
    };
    let top = cloud_texture(files, key.alt, cloud::top_path(key.alt)).await;
    let side = cloud_texture(files, key.main, cloud::side_path(key.main)).await;
    let cloud = (top.is_some() || side.is_some()).then_some(CloudSource { top, side });
    (sky, cloud)
}

async fn cloud_texture(files: &LocalFiles, id: u32, path: String) -> Option<(u32, Arc<Vec<u8>>)> {
    if id == 0 {
        return None;
    }
    match files.read(&path).await {
        Ok(bytes) => Some((id, Arc::new(bytes))),
        Err(error) => {
            warn!("XIVSIM_CREATOR cloud {path}: {error}");
            None
        }
    }
}
