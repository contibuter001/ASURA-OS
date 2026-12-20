//! Phase 2 handlers now live in their own modules. This file re-exports them so
//! older call sites keep compiling.

use crate::error::Result;

pub fn run_gpu(args: &[String]) -> Result<()> {
    crate::gpu::run_gpu(args)
}

pub fn run_cpu(args: &[String]) -> Result<()> {
    crate::cputune::run_cpu(args)
}

pub fn run_lighting(args: &[String]) -> Result<()> {
    crate::lighting::run_lighting(args)
}

pub fn run_rice(args: &[String]) -> Result<()> {
    crate::rice::run_rice(args)
}

pub fn run_fastfetch(args: &[String]) -> Result<()> {
    crate::fastfetch::run_fastfetch(args)
}

pub fn run_import(args: &[String]) -> Result<()> {
    crate::import::run_import(args)
}

pub fn run_aura(_args: &[String]) -> Result<()> {
    crate::lighting::run_lighting(&["state".into()])
}

pub fn run_hwcaps(args: &[String]) -> Result<()> {
    crate::hwcaps::run_hwcaps(args)
}

pub fn run_openrgb(_args: &[String]) -> Result<()> {
    crate::lighting::run_lighting(&["scan".into()])
}
