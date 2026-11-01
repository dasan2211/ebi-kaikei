fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--connection-file") {
        let connection_file = args.next().map(std::path::PathBuf::from);
        let result = match connection_file {
            Some(path) if args.next().is_none() => {
                ebi_kaikei_lib::application::mcp_bridge::run_stdio(&path)
            }
            _ => Err("Usage: ebi-kaikei-mcp --connection-file <path>".to_owned()),
        };
        if let Err(error) = result {
            eprintln!("EBI Kaikei MCP server: {error}");
            std::process::exit(1);
        }
    } else {
        eprintln!("Usage: ebi-kaikei-mcp --connection-file <path>");
        std::process::exit(2);
    }
}
