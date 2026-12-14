//! The command line of the core: every api called by its route, and the http server of the
//! routes react-doc's development server has (feature `server`).

use react_doc_core::api;
use serde_json::{json, Value};
use std::io::Read;

const USAGE: &str = "react-doc-core: the local backend of react-doc in Rust

  react-doc-core routes
      the apis: route, method, what it takes
  react-doc-core call <route> --page <doc page folder> [--type-file <type.yaml>]... [<json> | @<file> | -]
      one api called; its arguments a JSON mapping (- reads it from the standard input).
      Prints { code, message?, data? }; exits 0 when code is 0, 1 otherwise
  react-doc-core serve --page <doc page folder> [--port 45420] [--host 127.0.0.1] [--endpoint /__doc-asset] [--type-file <type.yaml>]...
      the routes over http, as the development server answers them (built with --features server)
";

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(2);
}

struct Options {
    position_list: Vec<String>,
    page: String,
    type_file_list: Vec<String>,
    port: u16,
    host: String,
    endpoint: String,
}

fn options_read(arg_list: &[String]) -> Options {
    let mut options = Options { position_list: Vec::new(), page: String::new(), type_file_list: Vec::new(), port: 45420, host: "127.0.0.1".to_string(), endpoint: "/__doc-asset".to_string() };
    let mut index = 0;
    while index < arg_list.len() {
        let arg = &arg_list[index];
        let mut value = || -> String {
            index += 1;
            arg_list.get(index).cloned().unwrap_or_else(|| fail(&format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--page" => options.page = value(),
            "--type-file" => options.type_file_list.push(value()),
            "--port" => options.port = value().parse().unwrap_or_else(|_| fail("--port is a number")),
            "--host" => options.host = value(),
            "--endpoint" => options.endpoint = value(),
            _ => options.position_list.push(arg.clone()),
        }
        index += 1;
    }
    options
}

fn main() {
    let arg_list: Vec<String> = std::env::args().skip(1).collect();
    let command = arg_list.first().map(String::as_str).unwrap_or("");
    let options = options_read(arg_list.get(1..).unwrap_or(&[]));
    match command {
        "routes" => {
            for one in api::api_list() {
                println!("{:<5} {:<36} {}", one.method, one.route, one.about);
            }
        }
        "call" => {
            let route = options.position_list.first().cloned().unwrap_or_else(|| fail(USAGE));
            let text = match options.position_list.get(1).map(String::as_str) {
                None => "{}".to_string(),
                Some("-") => {
                    let mut text = String::new();
                    std::io::stdin().read_to_string(&mut text).unwrap_or_else(|error| fail(&format!("cannot read the standard input: {error}")));
                    text
                }
                Some(one) if one.starts_with('@') => std::fs::read_to_string(&one[1..]).unwrap_or_else(|error| fail(&format!("cannot read {}: {error}", &one[1..]))),
                Some(one) => one.to_string(),
            };
            let mut args: Value = serde_json::from_str(&text).unwrap_or_else(|error| fail(&format!("the arguments are not JSON: {error}")));
            if !args.is_object() {
                fail("the arguments are a JSON mapping");
            }
            if !options.page.is_empty() {
                args["page"] = json!(options.page);
            }
            if !options.type_file_list.is_empty() {
                args["typeFileList"] = json!(options.type_file_list);
            }
            let answer = api::call(&route, &args);
            println!("{}", serde_json::to_string(&answer).unwrap_or_default());
            std::process::exit(if answer.is_ok() { 0 } else { 1 });
        }
        "serve" => {
            if options.page.is_empty() {
                fail("serve needs --page: the folder of the doc page");
            }
            #[cfg(feature = "server")]
            {
                let base = json!({ "page": options.page, "typeFileList": options.type_file_list, "isGitIgnoreChecked": true });
                if let Err(message) = react_doc_core::server::serve(&options.host, options.port, &options.endpoint, base) {
                    fail(&message);
                }
            }
            #[cfg(not(feature = "server"))]
            fail("this binary was built without the http server: cargo build --features server");
        }
        _ => {
            print!("{USAGE}");
            std::process::exit(if command.is_empty() || command == "help" || command == "--help" { 0 } else { 2 });
        }
    }
}
