//! The C, C++ and C# build files as manifests (dev-LANG), and the Java, Kotlin and Ruby ones (LG1). Each is read as text, nothing is run or
//! evaluated: a value that needs a variable (`${NAME}`, `$(Prop)`) is skipped.
//!
//! - `CMakeLists.txt`: a package where it names one, by `project(…)`, else its first
//!   `add_library`/`add_executable`; its text lists the targets, a target `add_test` runs marked
//!   `(test)`. A `CMakeLists.txt` with no project and no target (only `add_subdirectory`) is no
//!   package.
//! - `Makefile` (`makefile`, `GNUmakefile`) at the project root only: the root package, named
//!   after the folder.
//! - `meson.build`: a package where it calls `project('name', …)`.
//! - `*.csproj`: a package named by `<AssemblyName>` (else the file name), its root namespace
//!   (`<RootNamespace>`, else that name) kept for `using`; `<PackageReference>` is a NuGet
//!   dependency, `<ProjectReference>` an `imports` edge to that project; a test project (a
//!   reference to the test SDK, xUnit, NUnit or MSTest, or `<IsTestProject>true`) says so in its
//!   text.
//! - `*.sln`: a package named after the file that `contains` the projects it lists.
//! - `pom.xml`: a package named by its own `<artifactId>` that `contains` its `<module>`s.
//! - `build.gradle(.kts)`: a package named after its folder; `settings.gradle(.kts)`: a package
//!   named by `rootProject.name` that `contains` the projects it `include`s. Dependencies are not
//!   read, of Maven either.
//! - `*.gemspec`: a package named by `….name = "x"`, else the file name; `Gemfile`: a package named
//!   after its folder.

use super::manifest::{Dep, Manifest};
use super::{parent, resolve_rel};
use crate::types::Relation;

/// The files this module reads.
pub(crate) fn is_build_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    name == "CMakeLists.txt"
        || name == "meson.build"
        || matches!(name, "pom.xml" | "Gemfile")
        || GRADLE.contains(&name)
        || (lower.ends_with(".gemspec") && lower.len() > 8)
        || (path == name && matches!(name, "Makefile" | "makefile" | "GNUmakefile"))
        || (lower.ends_with(".csproj") && lower.len() > 7)
        || (lower.ends_with(".sln") && lower.len() > 4)
}

const GRADLE: [&str; 4] = [
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];

pub(crate) fn parse(name: &str, text: &str, m: &mut Manifest) {
    let lower = name.to_ascii_lowercase();
    if name == "CMakeLists.txt" {
        cmake(text, m);
    } else if name == "meson.build" {
        meson(text, m);
    } else if lower.ends_with(".csproj") {
        csproj(&name[..name.len() - 7], text, m);
    } else if lower.ends_with(".sln") {
        sln(&name[..name.len() - 4], text, m);
    } else if name == "pom.xml" {
        pom(text, m);
    } else if GRADLE.contains(&name) {
        gradle(name.starts_with("settings"), text, m);
    } else if name == "Gemfile" {
        m.ecosystem = "rubygems";
        m.package = Some((String::new(), "Gemfile".into()));
    } else if lower.ends_with(".gemspec") {
        gemspec(&name[..name.len() - 8], text, m);
    } else {
        m.ecosystem = "make";
        m.package = Some((String::new(), "Makefile".into()));
    }
}

/// `command(args…)` calls of a CMake file, the command lowercased, the arguments split on
/// white space with their quotes removed; comments dropped.
fn cmake_calls(text: &str) -> Vec<(String, Vec<String>)> {
    let clean: String = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = Vec::new();
    let mut rest = clean.as_str();
    while let Some(open) = rest.find('(') {
        let head = &rest[..open];
        let command: String = head
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let mut depth = 0usize;
        let mut end = rest.len();
        for (i, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let args = rest[open + 1..end.max(open + 1)]
            .split_whitespace()
            .map(|a| a.trim_matches('"').to_owned())
            .collect();
        if !command.is_empty() {
            out.push((command.to_ascii_lowercase(), args));
        }
        rest = &rest[(end + 1).min(rest.len())..];
    }
    out
}

/// A name as written, not one computed from a variable, generator expression or junk.
fn literal(s: &str) -> bool {
    !s.is_empty() && !s.contains(['$', '<', '>', '(', ')', '{', '}'])
}

fn cmake(text: &str, m: &mut Manifest) {
    m.ecosystem = "cmake";
    let calls = cmake_calls(text);
    let mut project = None;
    let mut targets: Vec<(&str, String)> = Vec::new();
    let mut tests: Vec<String> = Vec::new();
    for (command, args) in &calls {
        let first = args.first().filter(|a| literal(a)).cloned();
        match command.as_str() {
            "project" if project.is_none() => project = first,
            "add_library" | "add_executable" => {
                if let Some(t) = first
                    && !targets.iter().any(|(_, n)| *n == t)
                {
                    let kind = if command == "add_library" {
                        "add_library"
                    } else {
                        "add_executable"
                    };
                    targets.push((kind, t));
                }
            }
            "add_test" => {
                // `add_test(NAME n COMMAND target …)` or the old `add_test(n target …)`.
                let run = match args.iter().position(|a| a == "COMMAND") {
                    Some(i) => args.get(i + 1),
                    None => args.get(1),
                };
                tests.extend(run.filter(|r| literal(r)).cloned());
            }
            _ => {}
        }
    }
    let Some(name) = project.or_else(|| targets.first().map(|(_, n)| n.clone())) else {
        return;
    };
    let text = targets
        .iter()
        .map(|(kind, t)| {
            let test = if tests.contains(t) { " (test)" } else { "" };
            format!("{kind} {t}{test}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let text = if text.is_empty() {
        "CMake".to_owned()
    } else {
        format!("CMake: {text}")
    };
    m.package = Some((name, text));
}

fn meson(text: &str, m: &mut Manifest) {
    m.ecosystem = "meson";
    let Some(at) = text.find("project(") else {
        return;
    };
    let rest = text[at + 8..].trim_start();
    let Some(quote) = rest.chars().next().filter(|c| *c == '\'' || *c == '"') else {
        return;
    };
    if let Some(name) = rest[1..].split(quote).next().filter(|n| literal(n)) {
        m.package = Some((name.to_owned(), "Meson".into()));
    }
}

/// The text of each `<tag>…</tag>` element.
fn elements<'t>(text: &'t str, tag: &str) -> Vec<&'t str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(&open) {
        rest = &rest[i + open.len()..];
        // No end tag here: none further on either.
        let Some(j) = rest.find(&close) else { break };
        out.push(rest[..j].trim());
        rest = &rest[j..];
    }
    out
}

/// Each `<tag …>` start tag's text (up to its `>`), and what follows it up to the next `<tag`.
fn tags<'t>(text: &'t str, tag: &str) -> Vec<(&'t str, &'t str)> {
    let open = format!("<{tag}");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(&open) {
        rest = &rest[i + open.len()..];
        if !rest.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            continue;
        }
        let end = rest.find('>').unwrap_or(rest.len());
        let body_end = rest.find(&open).unwrap_or(rest.len());
        out.push((&rest[..end], &rest[end.min(body_end)..body_end]));
    }
    out
}

/// An XML attribute's value in a start tag (`Include="X"` or `Include='X'`).
fn attr<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let before = rest[..i].chars().last();
        rest = &rest[i + name.len()..];
        if before.is_some_and(|c| !c.is_whitespace()) {
            continue;
        }
        let after = rest.trim_start().strip_prefix('=')?.trim_start();
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        return after[1..].split(quote).next();
    }
    None
}

const TEST_PACKAGES: [&str; 6] = [
    "Microsoft.NET.Test.Sdk",
    "xunit",
    "xunit.v3",
    "NUnit",
    "MSTest",
    "MSTest.TestFramework",
];

fn csproj(stem: &str, text: &str, m: &mut Manifest) {
    m.ecosystem = "nuget";
    let first = |tag: &str| {
        elements(text, tag)
            .into_iter()
            .find(|v| literal(v))
            .map(str::to_owned)
    };
    let name = first("AssemblyName").unwrap_or_else(|| stem.to_owned());
    m.go_module = Some(first("RootNamespace").unwrap_or_else(|| name.clone()));
    for (tag, body) in tags(text, "PackageReference") {
        let Some(dep) = attr(tag, "Include").filter(|d| literal(d)) else {
            continue;
        };
        let version = attr(tag, "Version")
            .map(str::to_owned)
            .or_else(|| elements(body, "Version").first().map(|v| v.to_string()))
            .unwrap_or_default();
        if !m.deps.iter().any(|d| d.name == dep) {
            m.deps.push(Dep {
                ecosystem: "nuget",
                name: dep.to_owned(),
                version,
            });
        }
    }
    for (tag, _) in tags(text, "ProjectReference") {
        if let Some(dir) = attr(tag, "Include").and_then(|p| project_dir(&m.dir, p)) {
            m.links.push((Relation::Imports, format!("pkg:{dir}")));
        }
    }
    let test = first("IsTestProject").is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || (m.deps.iter()).any(|d| {
            TEST_PACKAGES
                .iter()
                .any(|t| t.eq_ignore_ascii_case(&d.name))
        });
    let output = first("OutputType").unwrap_or_else(|| "Library".into());
    let text = if test {
        "C# project (test)".to_owned()
    } else {
        format!("C# project ({output})")
    };
    m.package = Some((name, text));
}

/// The project-relative directory of a project file named relative to `dir` (`..\Core\Core.csproj`).
fn project_dir(dir: &str, path: &str) -> Option<String> {
    let path = path.trim().replace('\\', "/");
    if path.contains('$') || !path.to_ascii_lowercase().ends_with("proj") {
        return None;
    }
    Some(parent(&resolve_rel(dir, &path)?))
}

fn sln(stem: &str, text: &str, m: &mut Manifest) {
    m.ecosystem = "nuget";
    m.package = Some((stem.to_owned(), "Visual Studio solution".into()));
    // `Project("{type}") = "Name", "Path\Name.csproj", "{guid}"`
    for line in text
        .lines()
        .filter(|l| l.trim_start().starts_with("Project("))
    {
        let Some((_, rhs)) = line.split_once('=') else {
            continue;
        };
        let path = rhs.split(',').nth(1).map(|p| p.trim().trim_matches('"'));
        if let Some(dir) = path.and_then(|p| project_dir(&m.dir, p)) {
            let link = (Relation::Contains, format!("pkg:{dir}"));
            if !m.links.contains(&link) {
                m.links.push(link);
            }
        }
    }
}

/// `text` without each `from`…`to` (to the end when `to` is missing).
fn without(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(from) {
        out.push_str(&rest[..i]);
        let after = &rest[i + from.len()..];
        rest = after.find(to).map_or("", |j| &after[j + to.len()..]);
    }
    out + rest
}

/// The package and its `contains` edges to the folders of `modules`, relative to its own.
fn with_modules(kind: &str, name: String, modules: &[String], m: &mut Manifest) {
    for dir in modules.iter().filter_map(|p| resolve_rel(&m.dir, p)) {
        let link = (Relation::Contains, format!("pkg:{dir}"));
        if !m.links.contains(&link) {
            m.links.push(link);
        }
    }
    let text = match modules {
        [] => kind.to_owned(),
        some => format!("{kind}: {}", some.join(", ")),
    };
    m.package = Some((name, text));
}

/// Most modules one build file lists.
const MAX_MODULES: usize = 1_000;

fn pom(text: &str, m: &mut Manifest) {
    m.ecosystem = "maven";
    // What is left of the file says only what the project itself is.
    let mut own = without(text, "<!--", "-->");
    for tag in [
        "parent",
        "dependencies",
        "dependencyManagement",
        "build",
        "profiles",
        "reporting",
    ] {
        own = without(&own, &format!("<{tag}>"), &format!("</{tag}>"));
    }
    let first = |tag: &str| elements(&own, tag).into_iter().find(|v| literal(v));
    let name = first("artifactId").unwrap_or_default().to_owned();
    let modules: Vec<String> = (elements(&own, "module").into_iter())
        .filter(|v| literal(v) && !v.starts_with('/'))
        .map(|v| match v.strip_suffix(".xml") {
            Some(_) => parent(v),
            None => v.to_owned(),
        })
        .take(MAX_MODULES)
        .collect();
    with_modules("Maven", name, &modules, m);
}

/// The quoted strings that follow `rest` (`'a', "b"` or `("a", "b")`) and nothing else.
fn quoted(mut rest: &str) -> Vec<&str> {
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == '(');
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            return out;
        };
        let Some((value, after)) = rest[1..].split_once(quote) else {
            return out;
        };
        out.push(value);
        rest = after;
    }
}

fn gradle(settings: bool, text: &str, m: &mut Manifest) {
    m.ecosystem = "gradle";
    if !settings {
        m.package = Some((String::new(), "Gradle".into()));
        return;
    }
    let clean = without(text, "/*", "*/");
    let clean: Vec<&str> = (clean.lines())
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect();
    let name = (clean.iter())
        .filter_map(|l| {
            l.trim_start()
                .strip_prefix("rootProject.name")?
                .split_once('=')
        })
        .find_map(|(_, v)| {
            quoted(v)
                .first()
                .filter(|v| literal(v))
                .map(|v| v.to_string())
        });
    let clean = clean.join("\n");
    let mut modules: Vec<String> = Vec::new();
    for (i, word) in clean.match_indices("include") {
        let after = &clean[i + word.len()..];
        let whole = !clean[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
            && after.starts_with(|c: char| c.is_whitespace() || matches!(c, '(' | '"' | '\''));
        if !whole || modules.len() >= MAX_MODULES {
            continue;
        }
        // `:core:net` is the folder `core/net`.
        modules.extend(
            (quoted(after).into_iter())
                .filter(|v| literal(v))
                .map(|v| v.trim_start_matches(':').replace(':', "/")),
        );
    }
    modules.truncate(MAX_MODULES);
    with_modules("Gradle", name.unwrap_or_default(), &modules, m);
}

fn gemspec(stem: &str, text: &str, m: &mut Manifest) {
    m.ecosystem = "rubygems";
    let name = text.lines().find_map(|l| {
        let (left, right) = l.split_once('=')?;
        let named = left.trim().ends_with(".name");
        let name = quoted(right).first().copied()?;
        (named && literal(name)).then(|| name.to_owned())
    });
    m.package = Some((name.unwrap_or_else(|| stem.to_owned()), "Ruby gem".into()));
}

#[cfg(test)]
mod tests {
    use super::super::manifest;

    #[test]
    fn cmake_project_targets_and_tests() {
        let m = manifest::parse(
            "lib/CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.20)\n# add_library(commented out)\n\
             project(Ember VERSION 1.0 LANGUAGES C)\nadd_library(ember STATIC src/ember.c)\n\
             add_executable(ember_tests tests/t.c)\nadd_executable(${GEN} gen.c)\n\
             enable_testing()\nadd_test(NAME burns COMMAND ember_tests)\n",
            0,
        );
        assert_eq!(m.key(), "pkg:lib");
        assert_eq!(m.ecosystem, "cmake");
        assert_eq!(
            m.package,
            Some((
                "Ember".into(),
                "CMake: add_library ember, add_executable ember_tests (test)".into()
            ))
        );
        let only = manifest::parse("a/CMakeLists.txt", "add_subdirectory(b)\n", 0);
        assert!(only.package.is_none());
        let target = manifest::parse("CMakeLists.txt", "add_executable(tool main.cpp)", 0);
        assert_eq!(target.package.unwrap().0, "tool");
        // Unbalanced parentheses do not panic.
        assert!(
            manifest::parse("CMakeLists.txt", "project((((", 0)
                .package
                .is_none()
        );
        assert!(
            manifest::parse("CMakeLists.txt", "))) project(", 0)
                .package
                .is_none()
        );
    }

    #[test]
    fn makefile_and_meson() {
        assert!(manifest::is_manifest("Makefile"));
        assert!(!manifest::is_manifest("sub/Makefile"));
        let m = manifest::parse("Makefile", "all:\n\tcc main.c\n", 0);
        assert_eq!(m.package, Some((String::new(), "Makefile".into())));
        let m = manifest::parse("meson.build", "project('glow', 'c')\n", 0);
        assert_eq!(m.package.unwrap().0, "glow");
        assert!(
            manifest::parse("meson.build", "project(name)", 0)
                .package
                .is_none()
        );
    }

    #[test]
    fn csproj_and_sln() {
        let m = manifest::parse(
            "src/App/App.csproj",
            "<Project Sdk=\"Microsoft.NET.Sdk\">\n<PropertyGroup><OutputType>Exe</OutputType>\
             <RootNamespace>Lantern.App</RootNamespace></PropertyGroup>\n<ItemGroup>\n\
             <PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0.3\" />\n\
             <PackageReference Include='Serilog'><Version>3.1.1</Version></PackageReference>\n\
             <ProjectReference Include=\"..\\Core\\Core.csproj\" />\n\
             <ProjectReference Include=\"$(Gen)\\X.csproj\" />\n</ItemGroup>\n</Project>\n",
            0,
        );
        assert_eq!(m.key(), "pkg:src/App");
        assert_eq!(m.package, Some(("App".into(), "C# project (Exe)".into())));
        assert_eq!(m.go_module.as_deref(), Some("Lantern.App"));
        let deps: Vec<(String, String)> = m
            .deps
            .iter()
            .map(|d| (d.key(), d.version.clone()))
            .collect();
        assert_eq!(
            deps,
            [
                ("dep:nuget:Newtonsoft.Json".into(), "13.0.3".into()),
                ("dep:nuget:Serilog".into(), "3.1.1".into())
            ]
        );
        assert_eq!(
            m.links,
            [(crate::types::Relation::Imports, "pkg:src/Core".into())]
        );
        let t = manifest::parse(
            "tests/T.csproj",
            "<Project><ItemGroup><PackageReference Include=\"xunit\" Version=\"2.9.0\"/>\
             </ItemGroup></Project>",
            0,
        );
        assert_eq!(t.package.unwrap().1, "C# project (test)");
        let s = manifest::parse(
            "Lantern.sln",
            "Microsoft Visual Studio Solution File\nProject(\"{FAE04EC0}\") = \"App\", \
             \"src\\App\\App.csproj\", \"{1}\"\nEndProject\nProject(\"{2150E333}\") = \"Docs\", \
             \"Docs\", \"{2}\"\nEndProject\n",
            0,
        );
        assert_eq!(s.package.unwrap().0, "Lantern");
        assert_eq!(
            s.links,
            [(crate::types::Relation::Contains, "pkg:src/App".into())]
        );
        assert!(manifest::parse("x.csproj", "<Project", 0).package.is_some());
    }

    #[test]
    fn maven_and_gradle() {
        let m = manifest::parse(
            "app/pom.xml",
            "<project><parent><artifactId>up</artifactId></parent><artifactId>${x}</artifactId>\
             <artifactId>app</artifactId><modules><module>../lib</module><module>web/pom.xml</module>\
             <module>${gen}</module></modules><profiles><profile><modules><module>no</module>\
             </modules></profile></profiles></project>",
            0,
        );
        assert_eq!(m.package, Some(("app".into(), "Maven: ../lib, web".into())));
        let links: Vec<&str> = m.links.iter().map(|(_, k)| k.as_str()).collect();
        assert_eq!(links, ["pkg:lib", "pkg:app/web"]);
        // Groovy, with and without parentheses; a name that only starts like `include`.
        let m = manifest::parse(
            "settings.gradle",
            "rootProject.name = 'lamp' // the lamp\ninclude ':core:net', \"app\"\n/* include 'no' */\n\
             include('web')\nincludeBuild 'tooling'\nx.include 'no'\ninclude $names\n",
            0,
        );
        assert_eq!(m.package.unwrap().0, "lamp");
        let links: Vec<&str> = m.links.iter().map(|(_, k)| k.as_str()).collect();
        assert_eq!(links, ["pkg:core/net", "pkg:app", "pkg:web"]);
    }

    #[test]
    fn gems() {
        let m = manifest::parse("a/x.gemspec", "Gem.new do |s|\n s.name = NAME\nend\n", 0);
        assert_eq!(m.package, Some(("x".into(), "Ruby gem".into())));
        // Beside a `Gemfile`, whose path sorts first, the `.gemspec` still names the package.
        let mut both = manifest::parse("a/Gemfile", "gemspec\n", 0);
        both.merge(m);
        assert_eq!(both.path, "a/Gemfile");
        assert_eq!(both.package.unwrap().0, "x");
    }
}
