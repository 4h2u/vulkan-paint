//! QA for the neural backend gate.
//!
//! The editor does not depend on `vpaint-ai`. This suite checks the contract
//! that future UI must keep: no linked ONNX Runtime, no shared wgpu device,
//! sidecar argv only, and a tiny local ONNX fixture instead of downloaded weights.

use std::fs;
use std::time::Duration;

use vpaint_ai::{
    effect_sidecar_args, identity_onnx_fixture, parse_identity_fixture, probe, run_sidecar,
    BackendId, EffectKind, GpuPath, OrtLinkDecision, SidecarRequest,
};

#[test]
fn probe_recommends_an_external_process_and_not_the_app_device() {
    let report = probe();
    assert!(!report.shares_app_wgpu_device);
    assert!(!report.ort_linked);
    assert!(!report.rocm_ep_linked);
    assert!(report.webgpu_ep_is_second_vulkan_stack);
    assert_eq!(report.recommended, BackendId::ExternalSidecar);
    assert_eq!(report.gpu_path, GpuPath::ExternalProcess);
    assert_eq!(report.app_wgpu_pinned, "24.0.5");
    assert_eq!(report.ort_decision, OrtLinkDecision::NotLinked);
    assert!(report.ort_decision.reason().contains("not linked"));
}

#[test]
fn identity_fixture_is_embedded_and_has_no_weights() {
    let bytes = identity_onnx_fixture();
    assert!(bytes.len() < 256);
    let parsed = parse_identity_fixture(&bytes).expect("fixture");
    assert_eq!(parsed.op_type, "Identity");
    assert_eq!(parsed.opset, 13);
    assert_eq!(parsed.producer, "vpaint-ai");
}

#[test]
fn sidecar_contract_copies_a_file_without_a_shell_string() {
    let dir = std::env::temp_dir().join(format!("vpaint-qa-ai-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let input = dir.join("in.bin");
    let output = dir.join("out.bin");
    let model = dir.join("local.onnx");
    fs::write(&input, b"px").unwrap();
    fs::write(&model, identity_onnx_fixture()).unwrap();
    let script = dir.join("sidecar");
    fs::write(
        &script,
        "#!/bin/sh\ninput=\noutput=\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --input) input=$2; shift 2;;\n    --output) output=$2; shift 2;;\n    *) shift;;\n  esac\ndone\ncp \"$input\" \"$output\"\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&script).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script, permissions).unwrap();
    }
    let args = effect_sidecar_args(EffectKind::Inpaint, &input, &output, &model, None).unwrap();
    assert!(args.windows(2).any(|pair| pair[0] == "--effect" && pair[1] == "inpaint"));
    let written = run_sidecar(&SidecarRequest {
        program: script.display().to_string(),
        args,
        timeout: Duration::from_secs(5),
    })
    .unwrap();
    assert_eq!(written.bytes, 2);
    assert_eq!(fs::read(output).unwrap(), b"px");
    let _ = fs::remove_dir_all(dir);
}
