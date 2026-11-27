//! Writes the lattice plugin API package into `wit/` for `wit_bindgen`.

fn main() {
    lattice_wit::write_to("wit").expect("write the lattice WIT API package");
    println!("cargo:rerun-if-changed=build.rs");
    // lattice rewrites a local plugin's `wit/` with its own API before a
    // build it runs, so watching the folder keeps the pinned API the last
    // word.
    println!("cargo:rerun-if-changed=wit");
}
