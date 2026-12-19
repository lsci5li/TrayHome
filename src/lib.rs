#[allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code
)]
#[allow(clippy::type_complexity)]
mod api {
    include!(concat!(env!("OUT_DIR"), "/xaml.rs"));
}

#[allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code
)]
#[allow(clippy::upper_case_acronyms)]
mod diagnostic_api {
    include!(concat!(env!("OUT_DIR"), "/diagnostics.rs"));
}

mod diagnostics;
mod grid;
pub mod identity;
mod overflow_layout;
pub mod protocol;
pub mod settings;
mod taskbar;
mod view;
