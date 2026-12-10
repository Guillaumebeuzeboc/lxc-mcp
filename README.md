# lxc-mcp

This is not an official MCP server. It is just a learning project.

I am using this project to explore Rust and Model Context Protocol (MCP)
development by building a small server around the LXD `lxc` CLI.

## What it does

- Uses the Rust `rmcp` SDK and Tokio with stdio transport.
- Exposes tools to list, launch, start, stop, and delete LXD instances.
- Experiments with typed tool parameters, JSON responses, and subprocess handling.

## Build and run

You need a Rust toolchain supporting edition 2024. Running the tools also
requires the `lxc` CLI and access to a configured LXD daemon or remote.

```sh
cargo build --locked
cargo run --locked
```

The server communicates over stdin/stdout and is intended to be launched by
an MCP client, rather than used as an interactive CLI.

This is an unfinished experiment, not production-ready software. Some tools
can create or delete instances, so use it only with a disposable LXD environment.
See [todo.md](todo.md) for ideas still to explore.
