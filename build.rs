use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=xaml-apis.txt");
    println!("cargo:rerun-if-env-changed=TRAYHOME_WINMETADATA");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/trayhome.manifest");
    println!("cargo:rerun-if-env-changed=WINDRES");

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    resources(&out);
    let metadata = env::var_os("TRAYHOME_WINMETADATA").map_or_else(
        || {
            PathBuf::from(env::var_os("SystemRoot").expect("Windows SystemRoot is required"))
                .join("System32")
                .join("WinMetadata")
        },
        PathBuf::from,
    );
    assert!(
        metadata.join("Windows.UI.Xaml.winmd").is_file(),
        "missing Windows.UI.Xaml.winmd in {}",
        metadata.display()
    );

    windows_bindgen::Bindgen::new()
        .input(metadata)
        .output(out.join("xaml.rs"))
        .filter_file("xaml-apis.txt")
        .full()
        .write();

    windows_bindgen::Bindgen::new()
        .output(out.join("uia.rs"))
        .filters([
            "IUIAutomation::{ElementFromPoint, ElementFromHandle, ControlViewWalker, RawViewWalker}",
            "IUIAutomationElement::{CurrentAutomationId, CurrentName, CurrentClassName, CurrentProcessId, CurrentControlType, GetCurrentPattern}",
            "IUIAutomationTreeWalker::{GetParentElement, GetFirstChildElement, GetNextSiblingElement}",
            "IUIAutomationInvokePattern::Invoke",
            "IUIAutomationLegacyIAccessiblePattern::DoDefaultAction",
        ])
        .full()
        .write();

    windows_bindgen::Bindgen::new()
        .output(out.join("diagnostics.rs"))
        .filters([
            "IClassFactory",
            "IObjectWithSite",
            "IXamlDiagnostics",
            "IVisualTreeService",
            "IVisualTreeService2",
            "IVisualTreeService3",
            "IVisualTreeServiceCallback",
            "IVisualTreeServiceCallback2",
            "IDesktopWindowXamlSourceNative",
        ])
        .full()
        .write();
}

fn resources(out: &std::path::Path) {
    let ico = include_bytes!("assets/icon.ico");
    let count = u16::from_le_bytes(ico[4..6].try_into().unwrap());
    let mut group = ico[..6].to_vec();
    let mut data = Vec::new();
    // Microsoft .res files start with an empty resource record.
    resource(&mut data, 0, 0, &[]);
    for index in 0..count {
        let start = 6 + usize::from(index) * 16;
        let entry = &ico[start..start + 16];
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let id = index + 1;
        resource(&mut data, 3, id, &ico[offset..offset + size]);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    resource(&mut data, 14, 101, &group);
    resource(&mut data, 24, 1, include_bytes!("assets/trayhome.manifest"));
    let res = out.join("trayhome.res");
    fs::write(&res, data).expect("write Windows icon and manifest resources");
    let linker_input = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let object = out.join("trayhome-res.o");
        let tool = env::var_os("WINDRES").unwrap_or_else(|| "windres.exe".into());
        let status = Command::new(tool)
            .args(["-J", "res", "-O", "coff", "-i"])
            .arg(&res)
            .arg("-o")
            .arg(&object)
            .status()
            .expect("run MinGW-w64 windres");
        assert!(status.success(), "windres rejected the TrayHome resources");
        object
    } else {
        res
    };
    if env::var_os("CARGO_FEATURE_XAML_SMOKE").is_some() {
        // The isolated XAML test executable also needs maxversiontested.
        println!("cargo:rustc-link-arg={}", linker_input.display());
    } else {
        println!(
            "cargo:rustc-link-arg-bin=trayhome={}",
            linker_input.display()
        );
    }
}

fn resource(output: &mut Vec<u8>, kind: u16, id: u16, bytes: &[u8]) {
    output.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    output.extend_from_slice(&32_u32.to_le_bytes());
    for ordinal in [u16::MAX, kind, u16::MAX, id] {
        output.extend_from_slice(&ordinal.to_le_bytes());
    }
    output.extend_from_slice(&[0; 16]);
    output.extend_from_slice(bytes);
    output.resize(output.len().next_multiple_of(4), 0);
}
