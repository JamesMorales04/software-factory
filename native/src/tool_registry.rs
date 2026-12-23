//! Core-owned tool registry and tool packs (ADR-0051 W3).
//!
//! Tools are described as validated data: identity, handler kind, capability
//! class, effects, argument schema/contract, scope requirement, enabled flag and
//! pack membership. Core freezes the resolved definitions into an Assignment;
//! the Worker validates the same definitions and dispatches by kind, never by a
//! closed hardcoded id match. A custom/bounded id declared by the trusted
//! catalog is therefore usable, while an unknown or disabled tool fails closed.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::agent_tools::{
    AgentToolCatalogEntry, AgentToolError, ToolCapabilityClass, is_tool_id, schema_sha256,
    validate_tool_schema,
};

pub const TOOL_REGISTRY_REVISION: u32 = 1;
pub const MAX_PATCH_EDITS: usize = 64;

/// Supported Worker/Supervisor handler kinds. Tool ids are open data; the kind
/// selects one of these bounded, audited execution contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolKind {
    ReadFile,
    ListDir,
    Grep,
    WriteFile,
    PatchFile,
    DeleteFile,
    RenameFile,
    RunCommand,
    InstallTool,
    GatewayCall,
    McpTool,
}

impl ToolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadFile => "READ_FILE",
            Self::ListDir => "LIST_DIR",
            Self::Grep => "GREP",
            Self::WriteFile => "WRITE_FILE",
            Self::PatchFile => "PATCH_FILE",
            Self::DeleteFile => "DELETE_FILE",
            Self::RenameFile => "RENAME_FILE",
            Self::RunCommand => "RUN_COMMAND",
            Self::InstallTool => "INSTALL_TOOL",
            Self::GatewayCall => "GATEWAY_CALL",
            Self::McpTool => "MCP_TOOL",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "READ_FILE" => Some(Self::ReadFile),
            "LIST_DIR" => Some(Self::ListDir),
            "GREP" => Some(Self::Grep),
            "WRITE_FILE" => Some(Self::WriteFile),
            "PATCH_FILE" => Some(Self::PatchFile),
            "DELETE_FILE" => Some(Self::DeleteFile),
            "RENAME_FILE" => Some(Self::RenameFile),
            "RUN_COMMAND" => Some(Self::RunCommand),
            "INSTALL_TOOL" => Some(Self::InstallTool),
            "GATEWAY_CALL" => Some(Self::GatewayCall),
            "MCP_TOOL" => Some(Self::McpTool),
            _ => None,
        }
    }

    pub fn effect(self) -> ToolEffect {
        match self {
            Self::ReadFile | Self::ListDir | Self::Grep => ToolEffect::Read,
            Self::WriteFile => ToolEffect::Write,
            Self::PatchFile => ToolEffect::Patch,
            Self::DeleteFile => ToolEffect::Delete,
            Self::RenameFile => ToolEffect::Rename,
            Self::RunCommand | Self::InstallTool => ToolEffect::Execute,
            Self::GatewayCall | Self::McpTool => ToolEffect::Gateway,
        }
    }

    pub fn scope_requirement(self) -> ToolScopeRequirement {
        match self {
            Self::ReadFile
            | Self::ListDir
            | Self::Grep
            | Self::WriteFile
            | Self::PatchFile
            | Self::DeleteFile => ToolScopeRequirement::Path,
            Self::RenameFile => ToolScopeRequirement::RenamePaths,
            Self::RunCommand => ToolScopeRequirement::Argv,
            Self::InstallTool | Self::GatewayCall | Self::McpTool => ToolScopeRequirement::None,
        }
    }

    pub fn is_local_worker_tool(self) -> bool {
        !matches!(self, Self::McpTool)
    }

    pub fn is_write_effect(self) -> bool {
        matches!(
            self,
            Self::WriteFile | Self::PatchFile | Self::DeleteFile | Self::RenameFile
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolEffect {
    Read,
    Write,
    Patch,
    Delete,
    Rename,
    Execute,
    Gateway,
}

impl ToolEffect {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "READ",
            Self::Write => "WRITE",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Rename => "RENAME",
            Self::Execute => "EXECUTE",
            Self::Gateway => "GATEWAY",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "READ" => Some(Self::Read),
            "WRITE" => Some(Self::Write),
            "PATCH" => Some(Self::Patch),
            "DELETE" => Some(Self::Delete),
            "RENAME" => Some(Self::Rename),
            "EXECUTE" => Some(Self::Execute),
            "GATEWAY" => Some(Self::Gateway),
            _ => None,
        }
    }

    pub fn is_write(self) -> bool {
        matches!(
            self,
            Self::Write | Self::Patch | Self::Delete | Self::Rename
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolScopeRequirement {
    Path,
    RenamePaths,
    Argv,
    None,
}

impl ToolScopeRequirement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Path => "PATH",
            Self::RenamePaths => "RENAME_PATHS",
            Self::Argv => "ARGV",
            Self::None => "NONE",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "PATH" => Some(Self::Path),
            "RENAME_PATHS" => Some(Self::RenamePaths),
            "ARGV" => Some(Self::Argv),
            "NONE" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolDefinition {
    pub id: String,
    pub kind: ToolKind,
    pub effect: ToolEffect,
    pub capability_class: ToolCapabilityClass,
    pub read_only: bool,
    pub side_effects: bool,
    pub description: String,
    #[ts(type = "unknown")]
    pub argument_schema: Value,
    pub allowed_arguments: Vec<String>,
    pub required_arguments: Vec<String>,
    pub scope_requirement: ToolScopeRequirement,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct PatchEdit {
    pub old_text: String,
    pub new_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolPackDefinition {
    pub id: String,
    pub revision: u32,
    pub read_only: bool,
    pub tools: Vec<String>,
}

impl ToolPackDefinition {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty()
            || self.id.len() > 64
            || !self.id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            })
        {
            return Err("tool pack id is invalid".into());
        }
        if self.revision == 0 || self.tools.is_empty() || self.tools.len() > 32 {
            return Err("tool pack revision or tool membership is invalid".into());
        }
        let mut seen = BTreeSet::new();
        for tool in &self.tools {
            if !is_tool_id(tool) || !seen.insert(tool.as_str()) {
                return Err("tool pack contains an invalid or duplicate tool id".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolRegistry {
    pub revision: u32,
    pub tools: Vec<ToolDefinition>,
    pub packs: Vec<ToolPackDefinition>,
}

impl ToolRegistry {
    pub fn validate(&self) -> Result<(), String> {
        if self.revision == 0 || self.tools.is_empty() {
            return Err("tool registry revision/tools are invalid".into());
        }
        let mut ids = BTreeSet::new();
        for tool in &self.tools {
            tool.validate()?;
            if !ids.insert(tool.id.as_str()) {
                return Err("tool registry contains a duplicate tool id".into());
            }
        }
        let mut pack_ids = BTreeSet::new();
        for pack in &self.packs {
            pack.validate()?;
            if !pack_ids.insert(pack.id.as_str()) {
                return Err("tool registry contains a duplicate pack id".into());
            }
            for tool_id in &pack.tools {
                let Some(tool) = self.tools.iter().find(|tool| tool.id == *tool_id) else {
                    return Err(format!(
                        "pack {} references unknown tool {tool_id}",
                        pack.id
                    ));
                };
                if !tool.enabled {
                    return Err(format!(
                        "pack {} references disabled tool {tool_id}",
                        pack.id
                    ));
                }
                if pack.read_only && !tool.is_read_only() {
                    return Err(format!(
                        "read-only pack {} references mutating tool {tool_id}",
                        pack.id
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn definition(&self, id: &str) -> Option<&ToolDefinition> {
        self.tools.iter().find(|tool| tool.id == id)
    }

    pub fn pack(&self, id: &str) -> Option<&ToolPackDefinition> {
        self.packs.iter().find(|pack| pack.id == id)
    }

    pub fn digest(&self) -> String {
        schema_sha256(&serde_json::to_value(self).unwrap_or(Value::Null))
    }
}

impl ToolDefinition {
    pub fn is_read_only(&self) -> bool {
        self.read_only && !self.effect.is_write()
    }

    pub fn is_write_effect(&self) -> bool {
        self.effect.is_write()
    }

    pub fn validate(&self) -> Result<(), String> {
        if !is_tool_id(&self.id) {
            return Err("tool definition id is invalid".into());
        }
        if self.description.trim().is_empty() || self.description.len() > 512 {
            return Err(format!("tool {} description is invalid", self.id));
        }
        validate_tool_schema(&self.argument_schema)
            .map_err(|_| format!("tool {} argument schema is invalid", self.id))?;
        let canonical = kind_schema(self.kind);
        if self.kind.is_local_worker_tool() && self.argument_schema != canonical {
            return Err(format!(
                "tool {} schema does not match its bounded {} contract",
                self.id,
                self.kind.as_str()
            ));
        }
        let mut allowed = BTreeSet::new();
        for key in &self.allowed_arguments {
            if key.trim().is_empty() || key.len() > 64 || !allowed.insert(key.as_str()) {
                return Err(format!("tool {} allowed arguments are invalid", self.id));
            }
        }
        let mut required = BTreeSet::new();
        for key in &self.required_arguments {
            if !allowed.contains(key.as_str()) || !required.insert(key.as_str()) {
                return Err(format!("tool {} required arguments are invalid", self.id));
            }
        }
        if let Some(properties) = self
            .argument_schema
            .get("properties")
            .and_then(Value::as_object)
        {
            let schema_keys = properties
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>();
            if !allowed.is_empty() && schema_keys != allowed {
                return Err(format!(
                    "tool {} schema properties do not match allowed arguments",
                    self.id
                ));
            }
        }
        let schema_required = self
            .argument_schema
            .get("required")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        if !self.kind.is_local_worker_tool() {
            if self.effect != ToolEffect::Gateway {
                return Err(format!(
                    "tool {} MCP kind must have GATEWAY effect",
                    self.id
                ));
            }
            return Ok(());
        }
        if schema_required != required.iter().map(|key| (*key).to_owned()).collect() {
            return Err(format!(
                "tool {} required arguments do not match its schema",
                self.id
            ));
        }
        if self.effect != self.kind.effect()
            || self.scope_requirement != self.kind.scope_requirement()
        {
            return Err(format!(
                "tool {} effect/scope does not match its kind",
                self.id
            ));
        }
        let (capability_ok, read_only, side_effects) = match self.kind {
            ToolKind::ReadFile | ToolKind::ListDir | ToolKind::Grep => (
                self.capability_class == ToolCapabilityClass::ReadRepository,
                true,
                false,
            ),
            ToolKind::WriteFile
            | ToolKind::PatchFile
            | ToolKind::DeleteFile
            | ToolKind::RenameFile => (
                self.capability_class == ToolCapabilityClass::WriteScoped,
                false,
                true,
            ),
            ToolKind::RunCommand => (
                matches!(
                    self.capability_class,
                    ToolCapabilityClass::ExecuteFrozen | ToolCapabilityClass::ExecuteArbitrary
                ),
                false,
                true,
            ),
            ToolKind::InstallTool => (
                self.capability_class == ToolCapabilityClass::ExecuteFrozen,
                false,
                true,
            ),
            ToolKind::GatewayCall => (
                matches!(
                    self.capability_class,
                    ToolCapabilityClass::McpReadonly
                        | ToolCapabilityClass::ExternalSideEffect
                        | ToolCapabilityClass::Network
                ),
                false,
                true,
            ),
            ToolKind::McpTool => unreachable!("MCP tools returned above"),
        };
        if !capability_ok || self.read_only != read_only || self.side_effects != side_effects {
            return Err(format!(
                "tool {} capability/effects do not match its kind",
                self.id
            ));
        }
        Ok(())
    }
}

fn kind_schema(kind: ToolKind) -> Value {
    match kind {
        ToolKind::ReadFile | ToolKind::ListDir | ToolKind::DeleteFile => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path"],
            "properties": {
                "path": {"type": "string", "minLength": 1, "maxLength": 1000}
            }
        }),
        ToolKind::Grep => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path", "query"],
            "properties": {
                "path": {"type": "string", "minLength": 1, "maxLength": 1000},
                "query": {"type": "string", "minLength": 1, "maxLength": 200}
            }
        }),
        ToolKind::WriteFile => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path", "content"],
            "properties": {
                "path": {"type": "string", "minLength": 1, "maxLength": 1000},
                "content": {"type": "string"}
            }
        }),
        ToolKind::PatchFile => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["path", "edits"],
            "properties": {
                "path": {"type": "string", "minLength": 1, "maxLength": 1000},
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_PATCH_EDITS,
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["old_text", "new_text"],
                        "properties": {
                            "old_text": {"type": "string", "minLength": 1},
                            "new_text": {"type": "string"}
                        }
                    }
                }
            }
        }),
        ToolKind::RenameFile => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["from", "to"],
            "properties": {
                "from": {"type": "string", "minLength": 1, "maxLength": 1000},
                "to": {"type": "string", "minLength": 1, "maxLength": 1000}
            }
        }),
        ToolKind::RunCommand => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["argv"],
            "properties": {
                "argv": {"type": "array", "minItems": 1, "items": {"type": "string"}},
                "timeout_secs": {"type": "integer", "minimum": 1, "maximum": 300}
            }
        }),
        ToolKind::InstallTool => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["package"],
            "properties": {
                "package": {"type": "string", "minLength": 1, "maxLength": 128},
                "attr": {"type": "string", "minLength": 1, "maxLength": 128},
                "version": {"type": "string", "minLength": 1, "maxLength": 64},
                "reason": {"type": "string", "minLength": 1, "maxLength": 500}
            }
        }),
        ToolKind::GatewayCall => json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["tool", "arguments"],
            "properties": {
                "tool": {"type": "string", "minLength": 1, "maxLength": 128},
                "arguments": {"type": "object"}
            }
        }),
        ToolKind::McpTool => json!({
            "type": "object",
            "additionalProperties": true
        }),
    }
}

fn kind_description(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::ReadFile => "Read one bounded authorized repository file.",
        ToolKind::ListDir => "List one bounded authorized repository directory.",
        ToolKind::Grep => "Search bounded authorized repository files for a literal text query.",
        ToolKind::WriteFile => "Write complete content to one authorized repository file.",
        ToolKind::PatchFile => {
            "Apply bounded exact-match edits (old_text -> new_text) to one authorized repository file. Each old_text must occur exactly once."
        }
        ToolKind::DeleteFile => "Delete one authorized repository file.",
        ToolKind::RenameFile => {
            "Rename or move one authorized repository file within the allowed scope."
        }
        ToolKind::RunCommand => "Run one exact frozen acceptance check through the Supervisor.",
        ToolKind::InstallTool => {
            "Install one bounded nixpkgs package into the active environment revision within the frozen license policy."
        }
        ToolKind::GatewayCall => {
            "Call one authorized MCP tool through Core. Never connect to an MCP server directly."
        }
        ToolKind::McpTool => "MCP catalog tool reached through gateway_call.",
    }
}

fn definition_for(
    id: &str,
    kind: ToolKind,
    capability: ToolCapabilityClass,
    enabled: bool,
) -> ToolDefinition {
    let schema = kind_schema(kind);
    let allowed_arguments = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|properties| properties.keys().cloned().collect())
        .unwrap_or_default();
    let required_arguments = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    ToolDefinition {
        id: id.to_owned(),
        kind,
        effect: kind.effect(),
        capability_class: capability,
        read_only: matches!(
            kind,
            ToolKind::ReadFile | ToolKind::ListDir | ToolKind::Grep
        ),
        side_effects: !matches!(
            kind,
            ToolKind::ReadFile | ToolKind::ListDir | ToolKind::Grep
        ),
        description: kind_description(kind).to_owned(),
        argument_schema: schema,
        allowed_arguments,
        required_arguments,
        scope_requirement: kind.scope_requirement(),
        enabled,
    }
}

/// The code-owned built-in registry. The same data seeds the persisted catalog
/// and the frozen Worker assignment; no runtime id match is required.
pub fn builtin_registry() -> ToolRegistry {
    let tools = vec![
        definition_for(
            "read_file",
            ToolKind::ReadFile,
            ToolCapabilityClass::ReadRepository,
            true,
        ),
        definition_for(
            "list_dir",
            ToolKind::ListDir,
            ToolCapabilityClass::ReadRepository,
            true,
        ),
        definition_for(
            "grep",
            ToolKind::Grep,
            ToolCapabilityClass::ReadRepository,
            true,
        ),
        definition_for(
            "write_file",
            ToolKind::WriteFile,
            ToolCapabilityClass::WriteScoped,
            true,
        ),
        definition_for(
            "patch_file",
            ToolKind::PatchFile,
            ToolCapabilityClass::WriteScoped,
            true,
        ),
        definition_for(
            "delete_file",
            ToolKind::DeleteFile,
            ToolCapabilityClass::WriteScoped,
            true,
        ),
        definition_for(
            "rename_file",
            ToolKind::RenameFile,
            ToolCapabilityClass::WriteScoped,
            true,
        ),
        definition_for(
            "run_command",
            ToolKind::RunCommand,
            ToolCapabilityClass::ExecuteFrozen,
            true,
        ),
        definition_for(
            "install_tool",
            ToolKind::InstallTool,
            ToolCapabilityClass::ExecuteFrozen,
            true,
        ),
        definition_for(
            "gateway_call",
            ToolKind::GatewayCall,
            ToolCapabilityClass::McpReadonly,
            true,
        ),
        definition_for(
            "exec",
            ToolKind::RunCommand,
            ToolCapabilityClass::ExecuteArbitrary,
            true,
        ),
    ];
    let packs = vec![
        ToolPackDefinition {
            id: "read-only".into(),
            revision: TOOL_REGISTRY_REVISION,
            read_only: true,
            tools: vec!["read_file".into(), "list_dir".into(), "grep".into()],
        },
        ToolPackDefinition {
            id: "workspace-write".into(),
            revision: TOOL_REGISTRY_REVISION,
            read_only: false,
            tools: vec![
                "read_file".into(),
                "list_dir".into(),
                "grep".into(),
                "write_file".into(),
                "patch_file".into(),
                "delete_file".into(),
                "rename_file".into(),
            ],
        },
    ];
    ToolRegistry {
        revision: TOOL_REGISTRY_REVISION,
        tools,
        packs,
    }
}

pub fn builtin_definition(id: &str) -> Option<ToolDefinition> {
    builtin_registry()
        .tools
        .into_iter()
        .find(|tool| tool.id == id)
}

/// Resolve catalog data into the same bounded handler contract. Custom ids are
/// accepted only when they declare a supported local kind with the exact
/// canonical schema; unknown/disabled entries fail closed.
pub fn definition_from_catalog(entry: &AgentToolCatalogEntry) -> Result<ToolDefinition, String> {
    if !entry.enabled {
        return Err(format!("tool {} is disabled", entry.tool_id));
    }
    entry
        .validate()
        .map_err(|error: AgentToolError| error.to_string())?;
    if entry.tool_kind == ToolKind::McpTool {
        if entry.capability_class == ToolCapabilityClass::WriteScoped {
            return Err(format!(
                "MCP tool {} cannot declare WRITE_SCOPED",
                entry.tool_id
            ));
        }
        let allowed_arguments = entry
            .schema_json
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default();
        let required_arguments = entry
            .schema_json
            .get("required")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        return Ok(ToolDefinition {
            id: entry.tool_id.clone(),
            kind: ToolKind::McpTool,
            effect: ToolEffect::Gateway,
            capability_class: entry.capability_class,
            read_only: entry.read_only,
            side_effects: entry.side_effects,
            description: format!("MCP tool {}", entry.tool_id),
            argument_schema: entry.schema_json.clone(),
            allowed_arguments,
            required_arguments,
            scope_requirement: ToolScopeRequirement::None,
            enabled: entry.enabled,
        });
    }
    let canonical = kind_schema(entry.tool_kind);
    if entry.schema_json != canonical {
        return Err(format!(
            "tool {} schema does not match its bounded {} contract",
            entry.tool_id,
            entry.tool_kind.as_str()
        ));
    }
    let tool = definition_for(
        &entry.tool_id,
        entry.tool_kind,
        entry.capability_class,
        entry.enabled,
    );
    if tool.read_only != entry.read_only || tool.side_effects != entry.side_effects {
        return Err(format!(
            "tool {} catalog effects do not match its kind",
            entry.tool_id
        ));
    }
    tool.validate()?;
    Ok(tool)
}

pub fn resolve_tool_definition(
    id: &str,
    catalog: &[AgentToolCatalogEntry],
) -> Result<ToolDefinition, String> {
    if let Some(entry) = catalog.iter().find(|entry| entry.tool_id == id) {
        return definition_from_catalog(entry);
    }
    if let Some(tool) = builtin_definition(id) {
        return Ok(tool);
    }
    Err(format!("tool {id} is unknown or disabled"))
}

/// A pack validation result used by Core before freezing a V3 pack or a
/// provider assignment. It never requires `write_file`; read-only packs remain
/// valid, while mutating tools require frozen path scope and commands require
/// frozen checks.
pub fn validate_tool_pack(
    allowed_tools: &[String],
    spec: &crate::db::ActionSpec,
    gateway_tools: &[crate::tool_gateway::GatewayToolSummary],
    skills: &[crate::db::AssignmentSkill],
    catalog: &[AgentToolCatalogEntry],
) -> Result<Vec<ToolDefinition>, String> {
    if allowed_tools.is_empty() {
        return Err("AGENT_V3_TOOL_PACK_INVALID: a tool pack requires at least one tool".into());
    }
    let mut seen = BTreeSet::new();
    let mut definitions = Vec::with_capacity(allowed_tools.len());
    for tool_id in allowed_tools {
        if !is_tool_id(tool_id) || !seen.insert(tool_id.as_str()) {
            return Err("AGENT_V3_TOOL_PACK_INVALID: unsupported or duplicate Worker tool".into());
        }
        let definition = catalog
            .iter()
            .find(|entry| entry.tool_id == *tool_id)
            .map(definition_from_catalog)
            .transpose()?
            .or_else(|| {
                if catalog.is_empty() || tool_id == "gateway_call" {
                    builtin_definition(tool_id)
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                format!(
                    "AGENT_V3_TOOL_PACK_INVALID: tool {tool_id} is not declared by the trusted catalog"
                )
            })?;
        if !definition.enabled || !definition.kind.is_local_worker_tool() {
            return Err(format!(
                "AGENT_V3_TOOL_PACK_INVALID: tool {tool_id} is disabled or not a local Worker tool"
            ));
        }
        match definition.scope_requirement {
            ToolScopeRequirement::Path | ToolScopeRequirement::RenamePaths
                if definition.is_write_effect() && spec.allowed_paths.is_empty() =>
            {
                return Err(format!(
                    "AGENT_V3_TOOL_PACK_INVALID: {} has no ActionSpec path scope",
                    definition.id
                ));
            }
            ToolScopeRequirement::Argv if spec.checks.is_empty() => {
                return Err(format!(
                    "AGENT_V3_TOOL_PACK_INVALID: {} has no frozen check",
                    definition.id
                ));
            }
            ToolScopeRequirement::None if definition.kind == ToolKind::GatewayCall => {
                if gateway_tools.is_empty() {
                    return Err(format!(
                        "AGENT_V3_TOOL_PACK_INVALID: {} has no gateway tool",
                        definition.id
                    ));
                }
            }
            _ => {}
        }
        definitions.push(definition);
    }
    if !gateway_tools.is_empty() && !allowed_tools.iter().any(|tool| tool == "gateway_call") {
        return Err("AGENT_V3_TOOL_PACK_INVALID: gateway tools require gateway_call".into());
    }
    for tool in gateway_tools {
        if tool.id.trim().is_empty() || tool.server.trim().is_empty() || !tool.read_only {
            return Err(
                "AGENT_V3_TOOL_PACK_INVALID: a gateway tool must be read-only and identified"
                    .into(),
            );
        }
        if !catalog.is_empty()
            && !catalog.iter().any(|entry| {
                entry.tool_id == tool.id && entry.enabled && entry.tool_kind == ToolKind::McpTool
            })
        {
            return Err(format!(
                "AGENT_V3_TOOL_PACK_INVALID: gateway tool {} is not declared by the trusted catalog",
                tool.id
            ));
        }
    }
    for skill in skills {
        if skill.id.trim().is_empty() || skill.instructions.trim().is_empty() {
            return Err(
                "AGENT_V3_TOOL_PACK_INVALID: a skill is not identified or has no instructions"
                    .into(),
            );
        }
        if skill
            .tools
            .iter()
            .any(|tool| !allowed_tools.iter().any(|allowed| allowed == tool))
        {
            return Err(
                "AGENT_V3_TOOL_PACK_INVALID: an adopted skill requires a tool outside the V3 pack"
                    .into(),
            );
        }
    }
    Ok(definitions)
}

/// Schema digest helper used by migration/test fixtures to keep persisted
/// catalog entries aligned with the code-owned contracts.
pub fn kind_schema_sha256(kind: ToolKind) -> String {
    schema_sha256(&kind_schema(kind))
}

pub fn kind_schema_value(kind: ToolKind) -> Value {
    kind_schema(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action_spec(allowed: &[&str], checks: bool) -> crate::db::ActionSpec {
        crate::db::ActionSpec {
            schema_version: 1,
            project_id: "project".into(),
            repository: "/repo".into(),
            base_commit: "a".repeat(40),
            objective: "objective".into(),
            objective_sha256: "b".repeat(64),
            provider: "provider".into(),
            model: "model".into(),
            allowed_paths: allowed.iter().map(|path| (*path).to_owned()).collect(),
            excluded_paths: Vec::new(),
            checks: if checks {
                vec![crate::lead::SpecCheck {
                    id: "test".into(),
                    kind: "test".into(),
                    tags: Vec::new(),
                    description: "test".into(),
                    command: vec!["true".into()],
                    expect_exit: 0,
                    timeout_secs: 30,
                    environment_plan_id: None,
                    environment_spec_sha256: None,
                }]
            } else {
                Vec::new()
            },
            dependency_plan: None,
            dependencies_required: false,
            environment_plan_id: None,
            environment_plan_sha256: None,
            environment_spec_id: None,
            environment_spec_sha256: None,
            environment_builder_image: None,
            environment_builder_image_digest: None,
            environment_required: false,
        }
    }

    #[test]
    fn registry_is_valid_and_has_a_read_only_pack_without_write_file() {
        let registry = builtin_registry();
        registry.validate().unwrap();
        assert_eq!(registry.digest().len(), 64);
        let read_only = registry.pack("read-only").unwrap();
        assert!(read_only.read_only);
        assert!(!read_only.tools.iter().any(|tool| tool == "write_file"));
        assert_eq!(
            read_only.tools,
            vec!["read_file".to_string(), "list_dir".into(), "grep".into()]
        );
        for tool in &read_only.tools {
            assert!(registry.definition(tool).unwrap().is_read_only());
        }
    }

    #[test]
    fn read_only_pack_is_accepted_without_write_file_but_bad_packs_fail_closed() {
        let definitions = validate_tool_pack(
            &["read_file".into(), "list_dir".into(), "grep".into()],
            &action_spec(&["src"], false),
            &[],
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(definitions.len(), 3);
        assert!(definitions.iter().all(ToolDefinition::is_read_only));

        assert!(
            validate_tool_pack(
                &["write_file".into()],
                &action_spec(&[], false),
                &[],
                &[],
                &[],
            )
            .is_err()
        );
        assert!(
            validate_tool_pack(
                &["run_command".into()],
                &action_spec(&["src"], false),
                &[],
                &[],
                &[],
            )
            .is_err()
        );
        assert!(
            validate_tool_pack(
                &["gateway_call".into()],
                &action_spec(&["src"], false),
                &[],
                &[],
                &[],
            )
            .is_err()
        );
        assert!(
            validate_tool_pack(
                &["unknown_tool".into()],
                &action_spec(&["src"], false),
                &[],
                &[],
                &[],
            )
            .is_err()
        );
    }

    #[test]
    fn custom_catalog_tool_with_safe_kind_resolves_and_disabled_fails_closed() {
        let mut entry = AgentToolCatalogEntry {
            tool_id: "repo.inspect".into(),
            source_id: "workspace".into(),
            capability_class: ToolCapabilityClass::ReadRepository,
            read_only: true,
            side_effects: false,
            schema_json: kind_schema(ToolKind::ReadFile),
            schema_sha256: kind_schema_sha256(ToolKind::ReadFile),
            default_scope: Default::default(),
            roles: vec!["implementer".into()],
            enabled: true,
            tool_kind: ToolKind::ReadFile,
            scope_requirement: ToolScopeRequirement::Path,
            registered_by: "owner".into(),
            registered_at: "2026-12-22T00:00:00Z".into(),
        };
        let definition = definition_from_catalog(&entry).unwrap();
        assert_eq!(definition.kind, ToolKind::ReadFile);
        let definitions = validate_tool_pack(
            &["repo.inspect".into()],
            &action_spec(&["src"], false),
            &[],
            &[],
            &[entry.clone()],
        )
        .unwrap();
        assert_eq!(definitions[0].id, "repo.inspect");
        entry.enabled = false;
        assert!(definition_from_catalog(&entry).is_err());
    }
}
