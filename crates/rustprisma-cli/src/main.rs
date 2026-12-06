use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{SystemTime, UNIX_EPOCH},
};

use rustprisma::{GeneratedFiles, Schema, SchemaValue, generate, parse_and_validate};

const DEFAULT_SCHEMA: &str = "prisma/schema.prisma";

fn main() -> ExitCode {
    match execute(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn execute(arguments: Vec<OsString>) -> Result<(), String> {
    let options = Options::parse(arguments)?;
    if options.show_help {
        print_help();
        return Ok(());
    }
    if options.show_version {
        println!("rustprisma {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let source = fs::read_to_string(&options.schema)
        .map_err(|error| format!("cannot read {}: {error}", options.schema.display()))?;
    let schema =
        parse_and_validate(&source, options.schema.display().to_string()).map_err(|errors| {
            errors
                .into_iter()
                .map(|error| error.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })?;

    match options.command.as_deref() {
        Some("validate") => {
            println!("Schema is valid: {}", options.schema.display());
            Ok(())
        }
        Some("generate") => {
            let files =
                generate(&schema, options.schema.display().to_string()).map_err(|errors| {
                    errors
                        .into_iter()
                        .map(|error| error.to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                })?;
            let output = options
                .output
                .unwrap_or_else(|| default_output(&schema, &options.schema));
            write_generated(&output, &files)?;
            if options.verbose {
                for file in files.keys() {
                    eprintln!("generated {}", output.join(file).display());
                }
            }
            println!("Generated {} file(s) in {}", files.len(), output.display());
            Ok(())
        }
        _ => Err("expected a command: `validate` or `generate` (see --help)".to_owned()),
    }
}

struct Options {
    command: Option<String>,
    schema: PathBuf,
    output: Option<PathBuf>,
    verbose: bool,
    show_help: bool,
    show_version: bool,
}

impl Options {
    fn parse(arguments: Vec<OsString>) -> Result<Self, String> {
        let mut options = Self {
            command: None,
            schema: PathBuf::from(DEFAULT_SCHEMA),
            output: None,
            verbose: false,
            show_help: false,
            show_version: false,
        };
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let argument = argument.to_string_lossy();
            match argument.as_ref() {
                "--help" | "-h" => options.show_help = true,
                "--version" | "-V" => options.show_version = true,
                "--verbose" | "-v" => options.verbose = true,
                "--schema" => {
                    options.schema = arguments
                        .next()
                        .map(PathBuf::from)
                        .ok_or_else(|| "`--schema` requires a path".to_owned())?;
                }
                "--output" => {
                    options.output = Some(
                        arguments
                            .next()
                            .map(PathBuf::from)
                            .ok_or_else(|| "`--output` requires a path".to_owned())?,
                    );
                }
                _ if argument.starts_with('-') => {
                    return Err(format!("unknown option `{argument}`"));
                }
                _ if options.command.is_none() => options.command = Some(argument.into_owned()),
                _ => return Err(format!("unexpected argument `{argument}`")),
            }
        }
        Ok(options)
    }
}

fn default_output(schema: &Schema, schema_path: &Path) -> PathBuf {
    let schema_directory = schema_path.parent().unwrap_or_else(|| Path::new("."));
    let configured = schema
        .generator
        .as_ref()
        .and_then(|generator| {
            generator
                .properties
                .iter()
                .find(|property| property.name == "output")
        })
        .and_then(|property| match &property.value {
            SchemaValue::String(path) => Some(path.as_str()),
            _ => None,
        })
        .unwrap_or("generated");
    let configured = PathBuf::from(configured);
    if configured.is_absolute() {
        configured
    } else {
        schema_directory.join(configured)
    }
}

fn write_generated(output: &Path, files: &GeneratedFiles) -> Result<(), String> {
    if files
        .keys()
        .any(|name| Path::new(name).components().count() != 1)
    {
        return Err("generator returned an unsafe output path".to_owned());
    }
    let output_existed = output.exists();
    if output_existed && !output.is_dir() {
        return Err(format!(
            "output path is not a directory: {}",
            output.display()
        ));
    }
    fs::create_dir_all(output)
        .map_err(|error| format!("cannot create output directory: {error}"))?;
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let staging = parent.join(format!(".{name}.rustprisma-{}-{nonce}", std::process::id()));
    fs::create_dir(&staging)
        .map_err(|error| format!("cannot create staging directory: {error}"))?;
    let result = stage_and_commit(output, &staging, files);
    let cleanup_result = fs::remove_dir_all(&staging);
    if !output_existed && result.is_err() {
        let _ = fs::remove_dir(output);
    }
    result?;
    cleanup_result.map_err(|error| format!("cannot clean staging directory: {error}"))
}

fn stage_and_commit(
    output: &Path,
    staging: &Path,
    files: &BTreeMap<String, String>,
) -> Result<(), String> {
    let backup = staging.join("backup");
    fs::create_dir(&backup).map_err(|error| format!("cannot create staging backup: {error}"))?;
    for (name, contents) in files {
        fs::write(staging.join(name), contents)
            .map_err(|error| format!("cannot stage generated file `{name}`: {error}"))?;
    }
    format_staged_files(staging, files)?;

    let mut committed = Vec::<(PathBuf, Option<PathBuf>)>::new();
    for name in files.keys() {
        let destination = output.join(name);
        let previous = if destination.exists() {
            if !destination.is_file() {
                rollback(&committed);
                return Err(format!(
                    "generated file path is not a regular file: {}",
                    destination.display()
                ));
            }
            let backup_path = backup.join(name);
            if let Err(error) = fs::rename(&destination, &backup_path) {
                rollback(&committed);
                return Err(format!(
                    "cannot preserve existing generated file `{name}`: {error}"
                ));
            }
            Some(backup_path)
        } else {
            None
        };
        if let Err(error) = fs::rename(staging.join(name), &destination) {
            if let Some(previous) = &previous {
                let _ = fs::rename(previous, &destination);
            }
            rollback(&committed);
            return Err(format!("cannot install generated file `{name}`: {error}"));
        }
        committed.push((destination, previous));
    }
    Ok(())
}

fn format_staged_files(staging: &Path, files: &BTreeMap<String, String>) -> Result<(), String> {
    for name in files.keys() {
        let result = Command::new("rustfmt")
            .args(["--edition", "2024", "--config", "skip_children=true"])
            .arg(staging.join(name))
            .output();
        match result {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                return Err(format!(
                    "rustfmt failed for `{name}`: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("cannot start rustfmt for `{name}`: {error}")),
        }
    }
    Ok(())
}

fn rollback(committed: &[(PathBuf, Option<PathBuf>)]) {
    for (destination, previous) in committed.iter().rev() {
        let _ = fs::remove_file(destination);
        if let Some(previous) = previous {
            let _ = fs::rename(previous, destination);
        }
    }
}

fn print_help() {
    println!(
        "rustprisma {}\n\nUSAGE:\n    rustprisma <COMMAND> [OPTIONS]\n\nCOMMANDS:\n    validate    Parse and validate a schema\n    generate    Generate Rust source from a schema\n\nOPTIONS:\n    --schema <PATH>   Schema path (default: {DEFAULT_SCHEMA})\n    --output <PATH>   Generated output directory\n    --verbose         List generated files\n    -h, --help        Print help\n    -V, --version     Print version",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        ffi::OsString,
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{Options, write_generated};

    #[test]
    fn options_accept_schema_and_output_paths() {
        let options = Options::parse(vec![
            OsString::from("generate"),
            OsString::from("--schema"),
            OsString::from("prisma/custom.prisma"),
            OsString::from("--output"),
            OsString::from("src/generated"),
            OsString::from("--verbose"),
        ])
        .unwrap();

        assert_eq!(options.command.as_deref(), Some("generate"));
        assert_eq!(options.schema, PathBuf::from("prisma/custom.prisma"));
        assert_eq!(options.output, Some(PathBuf::from("src/generated")));
        assert!(options.verbose);
    }

    #[test]
    fn generation_updates_only_generated_files_and_preserves_neighbors() {
        let output = temporary_directory();
        fs::create_dir_all(&output).unwrap();
        fs::write(output.join("notes.txt"), "user-owned").unwrap();
        fs::write(output.join("mod.rs"), "pub mod old_user;\n").unwrap();
        let files = BTreeMap::from([
            ("mod.rs".to_owned(), "pub mod user;\n".to_owned()),
            ("user.rs".to_owned(), "pub struct User;\n".to_owned()),
        ]);

        write_generated(&output, &files).unwrap();

        assert_eq!(
            fs::read_to_string(output.join("mod.rs")).unwrap(),
            "pub mod user;\n"
        );
        assert_eq!(
            fs::read_to_string(output.join("user.rs")).unwrap(),
            "pub struct User;\n"
        );
        assert_eq!(
            fs::read_to_string(output.join("notes.txt")).unwrap(),
            "user-owned"
        );
        fs::remove_dir_all(output).unwrap();
    }

    fn temporary_directory() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "rustprisma-cli-test-{}-{nonce}",
            std::process::id()
        ))
    }
}
