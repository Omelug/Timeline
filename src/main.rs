#[cfg(not(target_arch = "wasm32"))]
mod native {
    pub fn main() -> eframe::Result<()> {
        timeline::web_entry::run()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    native::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
