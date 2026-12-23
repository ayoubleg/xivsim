//! Client-side automarkers and plugin window, provided by the optional native module.
//! Only reads the presentation snapshot. The session shares the signs it places with everybody, soft markers stay on this screen.
mod config;
mod encounter;
mod engine;
mod overlay;
mod pack;
mod priority;
mod window;

use config::Config;
use engine::{Engine, Metadata};
use serde::Deserialize;
use window::Panel;
use xivsim_plugin_api::{Descriptor, Draw, Output, Plugin, Shown, Static};

// A broken third-party preset must not cost a player their key bindings.
pub fn read_config<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Config, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

struct Lemegeton {
    meta: Metadata,
    panel: Panel,
    engine: Engine,
    config: Config,
}

pub fn descriptor() -> Descriptor {
    Descriptor {
        id: "lemegeton",
        name: "Lemegeton",
        shortcut: None,
        overlay: false,
        menu_labels: &[],
        create: |args| {
            let meta = pack::parse(include_bytes!("rules.generated.json")).expect("verified bundled rules");
            let panel = Panel::new(args, &meta.catalog);
            let mut config = Config::default();
            config.prepare(&meta.catalog);
            Box::new(Lemegeton {
                meta,
                panel,
                engine: Engine::default(),
                config,
            })
        },
    }
}
#[cfg(not(target_arch = "wasm32"))]
xivsim_plugin_api::export_plugin!(descriptor);

impl Plugin for Lemegeton {
    fn settings(&mut self, value: &serde_json::Value) {
        self.config = serde_json::from_value(value.clone()).unwrap_or_default();
        self.config.prepare(&self.meta.catalog);
        self.engine.reset();
    }
    fn reset(&mut self) {
        self.engine.reset();
        self.engine.fight.clear();
    }
    fn update(&mut self, st: &Static, shown: &Shown, out: &mut Output) {
        self.engine
            .observe(st, shown, shown.viewer, &self.config, &self.meta.encounters);
        out.signs = self.engine.hard;
    }
    fn draw(&mut self, _: &Static, shown: &Shown, draw: &mut Draw) -> Option<serde_json::Value> {
        if draw.open {
            self.panel.open = true;
        }
        if draw.hidden {
            return None;
        }
        let mut changed = overlay::paint(
            draw.ctx,
            &mut draw.textures,
            &self.engine,
            &mut self.config,
            shown,
            draw.project,
            self.panel.adjust && self.panel.open,
        );
        changed |= self.panel.draw(
            draw.ctx,
            &self.meta.catalog,
            &mut self.config,
            &mut self.engine,
            &mut draw.textures,
        );
        changed.then(|| serde_json::to_value(&self.config).ok()).flatten()
    }
}
