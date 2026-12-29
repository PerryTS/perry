//! `perry-container-compose` — Docker Compose-like experience for Apple Container / Podman.

pub mod backend;
pub mod capabilities;
pub mod cli;
pub mod compose;
pub mod config;
pub mod error;
pub mod installer;
pub mod orchestrate;
pub mod project;
pub mod rt;
pub mod service;
pub mod types;
pub mod verification;
pub mod workload;
pub mod yaml;

// An earlier `ContainerCommand` trait shape lived here as a `commands/` tree.
// The functionality is covered by the per-method orchestration on
// `ComposeService` (`run_command`/`start_command`/`build_command`/
// `inspect_command`) plus `orchestrate::orchestrate_service` for the
// single-service flow; the old tree was never compiled and is in git history.

#[cfg(any(test, feature = "test-utils"))]
pub mod testing;

// Re-exports
pub use backend::{
    AppleContainerProtocol, BackendProbeResult, CliBackend, CliProtocol, ContainerBackend,
    DockerProtocol, LimaProtocol, detect_backend, platform_candidates, probe_all_candidates,
};
pub use capabilities::{
    BackendCapabilities, EnforcementMode, FeatureSupport, NormalizationAction,
    NormalizationWarning, SelectMode, capabilities_for_backend, normalise_security_profile,
    normalise_spec_for, required_features, select_backend_for, unsupported_feature_names,
};
pub use compose::{ComposeEngine, resolve_startup_order};
pub use error::{ComposeError, Result};
pub use indexmap;
pub use installer::BackendInstaller;
pub use project::ComposeProject;
pub use types::{ComposeHandle, ComposeService, ComposeSpec};
pub use workload::{
    ExecutionStrategy, FailureStrategy, PolicySpec, PolicyTier, RunGraphOptions, RuntimeSpec,
    WorkloadEdge, WorkloadEnvValue, WorkloadGraph, WorkloadGraphEngine, WorkloadNode, WorkloadRef,
    get_workload_engine, register_workload_engine,
};
