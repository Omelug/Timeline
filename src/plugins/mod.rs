pub mod plugin;
pub mod proxy;
pub mod workers;

#[path = "../../plugins/aukro_phones/mod.rs"]
pub mod aukro_phones;
#[path = "../../plugins/aukro_price_axis/mod.rs"]
pub mod aukro_price_axis;
#[path = "../../plugins/aukro_watchers_axis/mod.rs"]
pub mod aukro_watchers_axis;
#[path = "../../plugins/gsmarena_api/mod.rs"]
pub mod gsmarena_api;
pub mod spec_map;
#[path = "../../plugins/star_plugin/mod.rs"]
pub mod star_plugin;
#[path = "../../plugins/txt_source/mod.rs"]
pub mod txt_source;
#[path = "../../plugins/yt_comments/mod.rs"]
pub mod yt_comments;

use crate::plugin::{SourcePlugin, ViewPlugin};

include!(concat!(env!("OUT_DIR"), "/external_plugins_gen.rs"));

pub fn all() -> Vec<Box<dyn SourcePlugin>> {
    let mut v: Vec<Box<dyn SourcePlugin>> = vec![
        Box::new(gsmarena_api::GsmarenaPlugin),
        Box::new(aukro_phones::AurkoPhonesPlugin),
        Box::new(txt_source::TxtPlugin),
        Box::new(yt_comments::YtCommentsPlugin),
        Box::new(yt_comments::YtVideoPlugin),
    ];
    v.extend(all_external());
    v
}

pub fn all_view_plugins() -> Vec<Box<dyn ViewPlugin>> {
    vec![
        Box::new(star_plugin::StarPlugin),
        Box::new(aukro_price_axis::AukrePricePlugin),
        Box::new(aukro_watchers_axis::AukreWatchersPlugin),
    ]
}
