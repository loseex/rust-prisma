use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{SystemTime, UNIX_EPOCH},
};

use rustprisma::{
    Client, Config, GeneratedFiles, Migration, MigrationSource, Schema, SchemaValue,
    generate_with_migrations, parse_and_validate, plan_migration,
};

mod introspection;

const DEFAULT_SCHEMA: &str = "prisma/schema.prisma";
const MIGRATIONS_DIRECTORY: &str = "migrations";
const DESTRUCTIVE_MARKER: &str = "-- rustprisma:destructive\n";

#[tokio::main]
async fn main() -> ExitCode {
    match execute(env::args_os().skip(1).collect()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn execute(arguments: Vec<OsString>) -> Result<(), String> {
    let options = Options::parse(arguments)?;
    if options.show_help {
        print_help();
        return Ok(());
    }
    if options.show_version {
        println!("rustprisma {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if options.force && options.command.as_deref() != Some("migrate") {
        return Err("`--force` is only supported by the `migrate` command".to_owned());
    }
    if options.command.as_deref() == Some("introspect") {
        return introspect(&options).await;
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
            let migrations_directory = migrations_directory(&options.schema);
            let migrations = read_migrations(&migrations_directory)?;
            let sources = migrations
                .iter()
                .map(|migration| migration.source.clone())
                .collect::<Vec<_>>();
            let files =
                generate_with_migrations(&schema, options.schema.display().to_string(), &sources)
                    .map_err(|errors| {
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
        Some("migrate") => migrate(&options, &schema, &source).await,
        _ => Err(
            "expected a command: `validate`, `generate`, `migrate`, or `introspect` (see --help)"
                .to_owned(),
        ),
    }
}

async fn introspect(options: &Options) -> Result<(), String> {
    if options.output.is_some() {
        return Err(
            "`--output` is not used by `introspect`; the schema is updated in place".to_owned(),
        );
    }
    let source = fs::read_to_string(&options.schema)
        .map_err(|error| format!("cannot read {}: {error}", options.schema.display()))?;
    let schema = rustprisma::parse(&source, options.schema.display().to_string())
        .map_err(|error| error.to_string())?;
    let generated = introspection::introspect(&schema).await?;
    parse_and_validate(&generated, options.schema.display().to_string()).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| error.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    write_schema(&options.schema, &generated)?;
    println!(
        "Introspected PostgreSQL schema into {}",
        options.schema.display()
    );
    Ok(())
}

fn write_schema(path: &Path, contents: &str) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| format!("schema path has no file name: {}", path.display()))?
        .to_string_lossy();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(
        ".{file_name}.rustprisma-{}-{nonce}.tmp",
        std::process::id()
    ));
    let backup = parent.join(format!(
        ".{file_name}.rustprisma-{}-{nonce}.bak",
        std::process::id()
    ));
    fs::write(&temporary, contents)
        .map_err(|error| format!("cannot stage introspected schema: {error}"))?;
    if let Err(error) = fs::rename(path, &backup) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("cannot preserve existing schema file: {error}"));
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::rename(&backup, path);
        let _ = fs::remove_file(&temporary);
        return Err(format!("cannot replace schema file: {error}"));
    }
    fs::remove_file(&backup)
        .map_err(|error| format!("schema was updated but backup could not be removed: {error}"))
}

struct Options {
    command: Option<String>,
    schema: PathBuf,
    output: Option<PathBuf>,
    verbose: bool,
    force: bool,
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
            force: false,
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
                "--force" => options.force = true,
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

struct MigrationOnDisk {
    source: MigrationSource,
    schema_snapshot: String,
}

async fn migrate(options: &Options, schema: &Schema, schema_source: &str) -> Result<(), String> {
    let database_config = database_config(schema)?;
    let directory = migrations_directory(&options.schema);
    let mut migrations = read_migrations(&directory)?;
    let previous_schema = migrations
        .last()
        .map(|migration| {
            parse_and_validate(
                &migration.schema_snapshot,
                format!("{}/schema.prisma", migration.source.version),
            )
            .map_err(|errors| {
                errors
                    .into_iter()
                    .map(|error| error.to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
        .transpose()?;
    let plan = plan_migration(
        previous_schema.as_ref(),
        schema,
        options.schema.display().to_string(),
    )
    .map_err(|errors| {
        errors
            .into_iter()
            .map(|error| error.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })?;

    if !plan.sql.trim().is_empty() {
        if plan.destructive && !options.force {
            return Err(
                "schema changes include destructive SQL; review the change and rerun with `migrate --force`"
                    .to_owned(),
            );
        }
        let version = next_migration_version(&directory)?;
        let sql = if plan.destructive {
            format!("{DESTRUCTIVE_MARKER}{}\n", plan.sql)
        } else {
            format!("{}\n", plan.sql)
        };
        let schema_snapshot = sanitized_schema_snapshot(schema_source, schema);
        write_migration(&directory, &version, &sql, &schema_snapshot)?;
        migrations.push(MigrationOnDisk {
            source: MigrationSource {
                version,
                sql,
                destructive: plan.destructive,
            },
            schema_snapshot,
        });
    }

    if !migrations.is_empty() {
        let client = Client::connect(database_config)
            .await
            .map_err(|error| error.to_string())?;
        let runtime_migrations = migrations
            .iter()
            .map(|migration| {
                Migration::new(
                    &migration.source.version,
                    &migration.source.sql,
                    migration.source.destructive,
                )
            })
            .collect::<Vec<_>>();
        let result = client.apply_migrations(&runtime_migrations).await;
        client.close().await;
        result.map_err(|error| error.to_string())?;
    }

    let sources = migrations
        .iter()
        .map(|migration| migration.source.clone())
        .collect::<Vec<_>>();
    let files = generate_with_migrations(schema, options.schema.display().to_string(), &sources)
        .map_err(|errors| {
            errors
                .into_iter()
                .map(|error| error.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })?;
    let output = options
        .output
        .as_deref()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_output(schema, &options.schema));
    write_generated(&output, &files)?;
    println!(
        "Migration history contains {} version(s); generated {} file(s) in {}",
        migrations.len(),
        files.len(),
        output.display()
    );
    Ok(())
}

fn migrations_directory(schema_path: &Path) -> PathBuf {
    schema_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(MIGRATIONS_DIRECTORY)
}

fn read_migrations(directory: &Path) -> Result<Vec<MigrationOnDisk>, String> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    if !directory.is_dir() {
        return Err(format!(
            "migration path is not a directory: {}",
            directory.display()
        ));
    }
    let mut entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|error| format!("cannot read migration entry: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    entries.retain(|entry| {
        entry.is_dir()
            && !entry
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
    });
    entries.sort();

    entries
        .into_iter()
        .map(|entry| {
            let version = entry
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("invalid migration directory name: {}", entry.display()))?
                .to_owned();
            let sql_path = entry.join("migration.sql");
            let schema_path = entry.join("schema.prisma");
            let sql = fs::read_to_string(&sql_path)
                .map_err(|error| format!("cannot read {}: {error}", sql_path.display()))?;
            let schema_snapshot = fs::read_to_string(&schema_path)
                .map_err(|error| format!("cannot read {}: {error}", schema_path.display()))?;
            let destructive = is_destructive_migration(&sql);
            Ok(MigrationOnDisk {
                source: MigrationSource {
                    version,
                    sql,
                    destructive,
                },
                schema_snapshot,
            })
        })
        .collect()
}

fn next_migration_version(directory: &Path) -> Result<String, String> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let latest = if directory.exists() {
        fs::read_dir(directory)
            .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
            .map(|entry| {
                entry
                    .map(|entry| entry.path())
                    .map_err(|error| format!("cannot read migration entry: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|entry| entry.is_dir())
            .filter_map(|entry| {
                entry
                    .file_name()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.starts_with('.'))
                    .map(str::to_owned)
            })
            .max()
    } else {
        None
    };
    let mut version = next_version_value(timestamp, latest.as_deref())?;
    loop {
        let candidate = format!("{version:020}");
        if !directory.join(&candidate).exists() {
            return Ok(candidate);
        }
        version = version
            .checked_add(1)
            .ok_or_else(|| "cannot allocate a unique migration version".to_owned())?;
    }
}

fn next_version_value(timestamp: u128, latest: Option<&str>) -> Result<u128, String> {
    let minimum = latest
        .map(|latest| {
            latest
                .parse::<u128>()
                .map_err(|_| "migration versions must be numeric timestamps".to_owned())?
                .checked_add(1)
                .ok_or_else(|| "cannot allocate a unique migration version".to_owned())
        })
        .transpose()?
        .unwrap_or_default();
    Ok(timestamp.max(minimum))
}

fn is_destructive_migration(sql: &str) -> bool {
    sql.lines().next() == Some(DESTRUCTIVE_MARKER.trim_end())
}

fn write_migration(
    directory: &Path,
    version: &str,
    sql: &str,
    schema_snapshot: &str,
) -> Result<(), String> {
    fs::create_dir_all(directory)
        .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;
    let destination = directory.join(version);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let staging = directory.join(format!(".{version}.staging-{}-{nonce}", std::process::id()));
    fs::create_dir(&staging)
        .map_err(|error| format!("cannot create migration staging directory: {error}"))?;
    let result = (|| {
        fs::write(staging.join("migration.sql"), sql)
            .map_err(|error| format!("cannot write staged migration SQL: {error}"))?;
        fs::write(staging.join("schema.prisma"), schema_snapshot)
            .map_err(|error| format!("cannot write staged schema snapshot: {error}"))?;
        fs::rename(&staging, &destination)
            .map_err(|error| format!("cannot install migration `{version}`: {error}"))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn database_config(schema: &Schema) -> Result<Config, String> {
    let url = schema
        .datasource
        .as_ref()
        .and_then(|datasource| {
            datasource
                .properties
                .iter()
                .find(|property| property.name == "url")
        })
        .ok_or_else(|| "datasource is missing its URL".to_owned())?;
    match &url.value {
        SchemaValue::String(url) => Ok(Config::new(url.clone())),
        SchemaValue::Call { name, arguments }
            if name == "env" && matches!(arguments.first(), Some(SchemaValue::String(_))) =>
        {
            let SchemaValue::String(variable) = &arguments[0] else {
                unreachable!();
            };
            Config::from_env(variable).map_err(|error| error.to_string())
        }
        _ => Err("datasource URL must be a string or env(\"NAME\")".to_owned()),
    }
}

fn sanitized_schema_snapshot(source: &str, schema: &Schema) -> String {
    let url_line = schema
        .datasource
        .as_ref()
        .and_then(|datasource| {
            datasource
                .properties
                .iter()
                .find(|property| property.name == "url")
        })
        .map(|property| property.span.line.saturating_sub(1));
    let Some(url_line) = url_line else {
        return source.to_owned();
    };
    let mut lines = source.lines().map(str::to_owned).collect::<Vec<_>>();
    if let Some(line) = lines.get_mut(url_line)
        && let Some((key, _)) = line.split_once('=')
    {
        *line = format!("{} = env(\"DATABASE_URL\")", key.trim_end());
    }
    let mut snapshot = lines.join("\n");
    if source.ends_with('\n') {
        snapshot.push('\n');
    }
    snapshot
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
        "rustprisma {}\n\nUSAGE:\n    rustprisma <COMMAND> [OPTIONS]\n\nCOMMANDS:\n    validate    Parse and validate a schema\n    generate    Generate Rust source from a schema and embed migrations\n    migrate     Create and apply a versioned PostgreSQL migration\n    introspect  Read PostgreSQL schema into the schema file (read-only)\n\nOPTIONS:\n    --schema <PATH>   Schema path (default: {DEFAULT_SCHEMA})\n    --output <PATH>   Generated output directory\n    --force           Allow destructive SQL for `migrate`\n    --verbose         List generated files\n    -h, --help        Print help\n    -V, --version     Print version",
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

    use super::{
        Options, is_destructive_migration, next_version_value, sanitized_schema_snapshot,
        write_generated,
    };
    use rustprisma::parse_and_validate;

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
    fn migrate_options_accept_force() {
        let options = Options::parse(vec![
            OsString::from("migrate"),
            OsString::from("--schema"),
            OsString::from("db/schema.prisma"),
            OsString::from("--force"),
        ])
        .unwrap();

        assert_eq!(options.command.as_deref(), Some("migrate"));
        assert!(options.force);
    }

    #[test]
    fn migration_snapshot_redacts_literal_database_urls() {
        let schema_source = r#"datasource db {
  provider = "postgresql"
  url = "postgres://user:secret@localhost/app"
}
model User {
  id Int @id
}
"#;
        let schema = parse_and_validate(schema_source, "schema.prisma").unwrap();

        let snapshot = sanitized_schema_snapshot(schema_source, &schema);

        assert!(!snapshot.contains("secret"));
        assert!(snapshot.contains("url = env(\"DATABASE_URL\")"));
    }

    #[test]
    fn migration_version_is_monotonic_when_clock_moves_backwards() {
        assert_eq!(
            next_version_value(100, Some("00000000000000000100")).unwrap(),
            101
        );
    }

    #[test]
    fn destructive_marker_is_independent_of_line_endings() {
        assert!(is_destructive_migration(
            "-- rustprisma:destructive\nDROP TABLE example;"
        ));
        assert!(is_destructive_migration(
            "-- rustprisma:destructive\r\nDROP TABLE example;"
        ));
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
