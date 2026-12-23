use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use xivsim_render::bg::weather::WeatherAmbient;
use xivsim_render::bg::LevelLighting;

pub(super) fn configure_local(lighting: &mut LevelLighting, scene: u8) {
    if scene == 4 {
        // The three character-shadow spots in the inn's `chara_light` layer.
        lighting.set_preview_shadow_spots(&[10_852_564, 10_852_565, 10_852_566]);
    }
}

/// A single cascade covers the portrait camera (up to 5.5 m from the stand)
/// and the nearby surfaces that can receive the character's shadow.
pub(super) fn spawn(commands: &mut Commands, root: Entity, weather: &mut WeatherAmbient) {
    let Some(sun) = weather.directional else {
        return;
    };
    let toward = Vec3::from_array(sun.dir);
    if !toward.is_finite() || toward.length_squared() == 0.0 || !sun.colour.iter().any(|&v| v > 0.0)
    {
        return;
    }
    weather.directional_shadows = true;
    let cascade = CascadeShadowConfigBuilder {
        num_cascades: 1,
        maximum_distance: 16.0,
        ..default()
    }
    .build();
    commands.spawn((
        DirectionalLight {
            // The custom materials supply the ENVB colour. Bevy supplies the map.
            illuminance: 0.0,
            shadow_maps_enabled: true,
            ..default()
        },
        cascade,
        crate::ui::video::sun_transform(toward),
        ChildOf(root),
    ));
}
