use std::fs::File;
use std::io::prelude::*;
use std::time::Duration;

use anyhow::{Result, anyhow};
use log::{error, info};
use rmcp::ErrorData as McpError;
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, tool::Parameters},
    model::{
        CallToolResult, Content, Implementation, InitializeResult, ProtocolVersion,
        ServerCapabilities, ServerInfo,
    },
    schemars, tool, tool_handler, tool_router,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::process::Stdio;
use tokio::process::Command;

type LXDInstancesResponse = Vec<Instance>;

#[derive(Debug, Deserialize)]
struct Instance {
    name: Option<String>,
    description: Option<String>,
    status: Option<String>,
    status_code: Option<u8>,
    created_at: Option<String>,
    last_used_at: Option<String>,
    location: Option<String>,
    #[serde(rename = "type")]
    instance_type: Option<String>,
    project: Option<String>,
    architecture: Option<String>,
    ephemeral: Option<bool>,
    stateful: Option<bool>,
    profiles: Option<Vec<String>>,
    config: Option<serde_json::Value>,
    devices: Option<serde_json::Value>,
    expanded_config: Option<serde_json::Value>,
    expanded_devices: Option<serde_json::Value>,
    backups: Option<serde_json::Value>,
    state: Option<serde_json::Value>,
    snapshots: Option<serde_json::Value>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[schemars(description = "Remote name to get the instance list from")]
pub struct MCPLXDRemote {
    remote: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[schemars(description = "Input for launching a new LXD instance")]
pub struct MCPLXDLaunch {
    #[schemars(description = "Optional remote name to launch the LXD instance on")]
    remote: Option<String>,
    #[schemars(description = "Name of the LXD instance")]
    name: String,
    #[schemars(description = "Name of the LXD image")]
    image: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[schemars(description = "Input for deleting an LXD instance")]
pub struct MCPLXDDelete {
    #[schemars(description = "Optional remote name to delete the LXD instance on")]
    remote: Option<String>,
    #[schemars(description = "Name of the LXD instance")]
    name: String,
    #[schemars(description = "Whether to force the deletion in case the instance isn't stopped")]
    #[serde(default)]
    force: bool,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[schemars(description = "Input for starting an LXD instance")]
pub struct MCPLXDStart {
    #[schemars(description = "Optional remote name to start the LXD instance on")]
    remote: Option<String>,
    #[schemars(description = "Name of the LXD instance")]
    name: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[schemars(description = "Input for stopping an LXD instance")]
pub struct MCPLXDStop {
    #[schemars(description = "Optional remote name to stop the LXD instance on")]
    remote: Option<String>,
    #[schemars(description = "Name of the LXD instance")]
    name: String,
    #[schemars(description = "Whether to force the stoppage in case the instance isn't stopped")]
    #[serde(default)]
    force: bool,
}

pub struct MCP {
    tool_router: ToolRouter<MCP>,
}

fn format_instance(instance: &Instance) -> String {
    format!(
        "Name: {}\nStatus: {}\nCreated_at: {}",
        instance.name.as_deref().unwrap_or("Unknown"),
        instance.status.as_deref().unwrap_or("Unknown"),
        instance.created_at.as_deref().unwrap_or("Unknown"),
    )
}

async fn make_lxc_request_json<T: DeserializeOwned>(cmd: &mut Command) -> Result<T> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let cmd_output = cmd.output().await?;
    if !cmd_output.status.success() {
        let stderr = String::from_utf8_lossy(&cmd_output.stderr);
        return Err(anyhow!(
            "lxc command failed with status {}: {}",
            cmd_output.status,
            stderr.trim()
        ));
    }
    let json_response = serde_json::from_slice(&cmd_output.stdout)?;
    Ok(json_response)
}

async fn make_lxc_request(
    cmd: &mut Command,
    timeout_duration: Duration,
) -> Result<CallToolResult, McpError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let cmd_output = match tokio::time::timeout(timeout_duration, cmd.output()).await {
        Err(_) => {
            return Ok(CallToolResult::error(vec![Content::text(format!(
                "lxc cmd timed out after: {}s",
                timeout_duration.as_secs()
            ))]));
        }
        Ok(cmd_result) => cmd_result
            .map_err(|e| McpError::internal_error(format!("lxc command failed: {}", e), None))?,
    };
    if !cmd_output.status.success() {
        let stderr = String::from_utf8_lossy(&cmd_output.stderr);
        return Err(McpError::internal_error(
            format!(
                "lxc command failed with status {}: {}",
                cmd_output.status,
                stderr.trim()
            ),
            None,
        ));
    }
    let response = String::from_utf8(cmd_output.stdout)
        .map(Content::text)
        .map_err(|e| McpError::internal_error(format!("Failed to decode UTF8 {}", e), None))?;
    Ok(CallToolResult::success(vec![response]))
}

#[tool_router]
impl MCP {
    fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Get LXD instances available for a remote.")]
    async fn get_lxd_instances(
        &self,
        Parameters(MCPLXDRemote { remote }): Parameters<MCPLXDRemote>,
    ) -> Result<CallToolResult, McpError> {
        let mut cmd = Command::new("lxc");
        cmd.arg("list")
            .arg(format!("{remote}:"))
            .arg("--format")
            .arg("json");
        let data = make_lxc_request_json::<LXDInstancesResponse>(&mut cmd)
            .await
            .map_err(|err| {
                McpError::internal_error(format!("unable to fetch instances: {err}"), None)
            })?;

        if data.is_empty() {
            return Err(McpError::internal_error("No instance found", None));
        }
        Ok(CallToolResult::success(
            data.iter()
                .map(format_instance)
                .map(Content::text)
                .collect::<Vec<_>>(),
        ))
    }

    #[tool(description = "Launch an LXD instance")]
    async fn launch_lxd_instance(&self, Parameters(params): Parameters<MCPLXDLaunch>) -> String {
        let mut cmd = Command::new("lxc");
        let remote = params
            .remote
            .as_deref()
            .map(|r| format!("{r}:"))
            .unwrap_or_default();
        cmd.arg("launch")
            .arg(format!("{remote}{}", params.image))
            .arg(format!("{remote}{}", params.name));
        match make_lxc_request(&mut cmd, Duration::from_secs(120)).await {
            Ok(_) => format!("Successfully launched instance {}", params.name),
            Err(err) => {
                eprintln!("Unable to launch instance: {err}");
                format!("unable to launch instance: {err}")
            }
        }
    }

    #[tool(description = "Delete an LXD instance")]
    async fn delete_lxd_instance(
        &self,
        Parameters(params): Parameters<MCPLXDDelete>,
    ) -> Result<CallToolResult, McpError> {
        let mut cmd = Command::new("lxc");
        let remote = params
            .remote
            .as_deref()
            .map(|r| format!("{r}:"))
            .unwrap_or_default();
        cmd.arg("delete").arg(format!("{remote}{}", params.name));

        if params.force {
            cmd.arg(format!("--force"));
        }

        make_lxc_request(&mut cmd, Duration::from_secs(120)).await
    }

    #[tool(description = "Start an LXD instance")]
    async fn start_lxd_instance(
        &self,
        Parameters(params): Parameters<MCPLXDStart>,
    ) -> Result<CallToolResult, McpError> {
        let mut cmd = Command::new("lxc");
        let remote = params
            .remote
            .as_deref()
            .map(|r| format!("{r}:"))
            .unwrap_or_default();
        cmd.arg("start").arg(format!("{remote}{}", params.name));

        make_lxc_request(&mut cmd, Duration::from_secs(120)).await
    }

    #[tool(description = "Stop an LXD instance")]
    async fn stop_lxd_instance(
        &self,
        Parameters(params): Parameters<MCPLXDStop>,
    ) -> Result<CallToolResult, McpError> {
        let mut cmd = Command::new("lxc");
        let remote = params
            .remote
            .as_deref()
            .map(|r| format!("{r}:"))
            .unwrap_or_default();
        cmd.arg("stop").arg(format!("{remote}{}", params.name));

        if params.force {
            cmd.arg(format!("--force"));
        }

        make_lxc_request(&mut cmd, Duration::from_secs(120)).await
    }
}

#[tool_handler]
impl ServerHandler for MCP {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            ..Default::default()
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let transport = (tokio::io::stdin(), tokio::io::stdout());
    let service = MCP::new().serve(transport).await?;
    service.waiting().await?;
    Ok(())
}
