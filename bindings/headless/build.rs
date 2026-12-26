//! Puts the fonts the kit draws with beside the executable built here, as `resources.lock.json` lists
//! them: from a kition-resources checkout, `KITION_RESOURCES_DIR`, or `kition-resources` beside this repository.

fn main() {
    kition_resources::place_beside_program(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
}
