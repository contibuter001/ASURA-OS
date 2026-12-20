use crate::error::{err, Result};
use crate::gpumode::{run_gpu_mode, toren_gpu_bin};
use crate::gpumux::run_gpu_mux;
use crate::gputune::run_gpu_tune;
use crate::hwcaps::detect_capability;
use crate::util::{look_path, print_json, unavailable};

pub fn run_gpu(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(err("gpu needs a subcommand: caps|mode|tune"));
    }
    if look_path(&toren_gpu_bin()).is_none()
        && args[0] != "apply"
        && args[0] != "hook"
        && args[0] != "vm"
    {
        return unavailable(
            &format!("gpu {}", args[0]),
            &format!("{} is not installed", toren_gpu_bin()),
            &args[1..],
        );
    }
    match args[0].as_str() {
        "caps" => print_json(&detect_capability()?),
        "mode" => run_gpu_mode(&args[1..]),
        "tune" => run_gpu_tune(&args[1..]),
        "mux" => run_gpu_mux(&args[1..]),
        "apply" | "hook" | "vm" => unavailable(
            &format!("gpu {}", args[0]),
            "GPU passthrough is not set up by Toren yet",
            &args[1..],
        ),
        other => Err(err(format!("unknown gpu subcommand: {other}"))),
    }
}
