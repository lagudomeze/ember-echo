use bevy_app::prelude::*;
use bevy_asset::Asset;
use bevy_ecs::prelude::*;

pub trait Scenable {
    type Asset: Asset;
}

fn main() {
    println!("Hello, world!");
}
