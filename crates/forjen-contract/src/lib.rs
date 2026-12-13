//! Data contracts of FORJEN: what a project declares (`forjen.toml`), what FORJEN owns in a repository
//! (`forjen.lock`), what an analysis measures and what a verification reports.
//!
//! This crate has no side effects: no filesystem, no processes, no network. Everything else reads these
//! types, and external consumers read the JSON they serialize to.

pub mod analysis;
pub mod compat;
pub mod evidence;
pub mod exec;
pub mod finding;
pub mod fleet;
pub mod flow;
pub mod harness;
pub mod index;
pub mod inventory;
pub mod lab;
pub mod lifecycle;
pub mod live;
pub mod lock;
pub mod mutation;
pub mod pack;
pub mod perf;
pub mod pipeline;
pub mod profile;
pub mod report;
pub mod run;

/// Version of the on-disk and JSON contracts. A reader refuses a newer schema instead of guessing.
pub const SCHEMA: u32 = 1;

pub(crate) fn schema_version() -> u32 {
    SCHEMA
}

/// A document of `kind` that carries `schema`: refused when newer than this FORJEN, or zero.
pub(crate) fn check_schema(kind: &str, schema: u32) -> Result<(), String> {
    if schema > SCHEMA {
        return Err(format!("{kind} schema {schema} is newer than this FORJEN ({SCHEMA})"));
    }
    if schema == 0 {
        return Err(format!("{kind} schema must be 1 or greater"));
    }
    Ok(())
}

/// Process exit codes shared by every command that judges something.
pub mod exit {
    /// Everything that was required ran and passed.
    pub const PASS: i32 = 0;
    /// The code or a required check failed.
    pub const FAIL: i32 = 1;
    /// FORJEN could not judge: missing tool, missing base, insufficient evidence, incompatible schema.
    pub const UNABLE: i32 = 126;
}

/// The JSON Schema of each document FORJEN reads or writes, by name.
pub fn schemas() -> Vec<(&'static str, String)> {
    /// Keys in one order whatever features the build gave `serde_json`: the text is compared byte by byte.
    fn sorted(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let ordered: std::collections::BTreeMap<String, serde_json::Value> = map.into_iter().map(|(k, v)| (k, sorted(v))).collect();
                serde_json::Value::Object(ordered.into_iter().collect())
            }
            serde_json::Value::Array(items) => serde_json::Value::Array(items.into_iter().map(sorted).collect()),
            other => other,
        }
    }
    fn text<T: schemars::JsonSchema>() -> String {
        let schema = serde_json::to_value(schemars::schema_for!(T)).expect("a schema always serializes");
        let mut text = serde_json::to_string_pretty(&sorted(schema)).expect("a schema always serializes");
        text.push('\n');
        text
    }
    vec![
        ("profile", text::<profile::Profile>()),
        ("lock", text::<lock::Lock>()),
        ("verify-report", text::<report::VerifyReport>()),
        ("check-report", text::<report::CheckReport>()),
        ("backtest-report", text::<report::BacktestReport>()),
        ("mutation-report", text::<mutation::MutationReport>()),
        ("certification", text::<evidence::Certification>()),
        ("approval", text::<evidence::Approval>()),
        ("language", text::<pack::LanguageDef>()),
        ("stack", text::<pack::StackDef>()),
        ("pack", text::<pack::PackManifest>()),
        ("run-report", text::<run::RunReport>()),
        ("run-list", text::<run::RunList>()),
        ("run-detail", text::<run::RunDetail>()),
        ("run-explanation", text::<run::Explanation>()),
        ("engine-snapshot", text::<run::Snapshot>()),
        ("engine-reservations", text::<run::Reservations>()),
        ("engine-operation", text::<run::Operation>()),
        ("external-run", text::<run::ExternalRun>()),
        ("run-log-record", text::<run::LogRecord>()),
        ("resource-list", text::<Vec<run::ResourceView>>()),
        ("pack-lint", text::<pack::LintReport>()),
        ("fleet", text::<fleet::Fleet>()),
        ("fleet-report", text::<fleet::FleetReport>()),
        ("harness", text::<harness::HarnessManifest>()),
        ("harness-discovery", text::<harness::HarnessDiscovery>()),
        ("checkout-report", text::<harness::CheckoutReport>()),
        ("harness-report", text::<harness::HarnessReport>()),
        ("pipeline-map", text::<pipeline::PipelineMap>()),
        ("repo-inventory", text::<inventory::RepoInventory>()),
        ("inventory-report", text::<inventory::InventoryReport>()),
        ("inventory-tasks", text::<inventory::InventoryTasks>()),
        ("lab-gate", text::<flow::Gate>()),
        ("lab-change", text::<flow::Change>()),
        ("flow-report", text::<flow::FlowReport>()),
        ("velocity-report", text::<flow::VelocityReport>()),
        ("live-flow", text::<live::LiveFlow>()),
        ("delivery-observation", text::<live::DeliveryObservation>()),
        ("lab-session", text::<lab::Session>()),
        ("lab-report", text::<lab::LabReport>()),
        ("lab-proposal", text::<lab::Proposal>()),
        ("lab-evaluation", text::<lab::Evaluation>()),
        ("lab-review", text::<lab::Review>()),
        ("lab-inventory", text::<lab::Inventory>()),
        ("lab-opportunities", text::<lab::OpportunityList>()),
        ("lab-proposal-list", text::<lab::ProposalList>()),
        ("perf-report", text::<perf::PerfReport>()),
        ("perf-experiment", text::<perf::ExperimentFile>()),
        ("perf-experiment-result", text::<perf::ExperimentResult>()),
        ("perf-experiment-list", text::<perf::ExperimentList>()),
        ("bottleneck-report", text::<perf::BottleneckReport>()),
        ("pack-catalog", text::<pack::PackCatalog>()),
        ("pack-history", text::<pack::PackHistory>()),
        ("doctor-report", text::<evidence::DoctorReport>()),
        ("schema-index", text::<index::SchemaIndex>()),
        ("feature-list", text::<index::FeatureList>()),
        ("self-check", text::<lifecycle::SelfCheck>()),
        ("tools-report", text::<lifecycle::ToolsReport>()),
    ]
}

#[cfg(test)]
mod schema_tests {
    /// The schemas in `schemas/` are what this version reads and writes. Regenerate with
    /// `FORJEN_WRITE_SCHEMAS=1 cargo test -p forjen-contract schemas_are_current`.
    #[test]
    fn schemas_are_current() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
        for (name, text) in super::schemas() {
            let file = dir.join(format!("{name}.v{}.json", super::SCHEMA));
            if std::env::var_os("FORJEN_WRITE_SCHEMAS").is_some() {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&file, &text).unwrap();
            }
            let committed = std::fs::read_to_string(&file).unwrap_or_default();
            assert!(
                committed == text,
                "{} is stale: a contract changed. Regenerate it, and raise SCHEMA if old documents no longer parse.",
                file.display()
            );
        }
    }

    /// Every released version's schemas, frozen in `schemas/baseline/<version>/`, are still read the same
    /// way: what changed since only added. A document no version published yet is not held to anything.
    #[test]
    fn released_contracts_stayed_additive() {
        let current: std::collections::BTreeMap<&str, String> = super::schemas().into_iter().collect();
        let baselines = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/baseline");
        let mut read = 0;
        let mut broken = Vec::new();
        for version in std::fs::read_dir(&baselines).unwrap().flatten() {
            for file in std::fs::read_dir(version.path()).unwrap().flatten() {
                let name = file.file_name().to_string_lossy().trim_end_matches(&format!(".v{}.json", super::SCHEMA)).to_string();
                let old: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file.path()).unwrap()).unwrap();
                let Some(now) = current.get(name.as_str()) else {
                    broken.push(format!("{}: {name} is gone", version.file_name().to_string_lossy()));
                    continue;
                };
                let new: serde_json::Value = serde_json::from_str(now).unwrap();
                let release = version.file_name().to_string_lossy().into_owned();
                let printed = super::index::COMMAND_OUTPUTS.iter().any(|(_, document)| *document == name);
                let found = if printed { super::compat::breaks_printed(&old, &new) } else { super::compat::breaks(&old, &new) };
                broken.extend(found.into_iter().map(|b| format!("{release} {name}: {b}")));
                read += 1;
            }
        }
        assert!(read >= 19, "the baselines were not found");
        assert!(broken.is_empty(), "a released contract changed in a way that breaks its readers:\n{}", broken.join("\n"));
    }
}
