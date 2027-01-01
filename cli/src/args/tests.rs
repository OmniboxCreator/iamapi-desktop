use super::*;

fn parsed(args: &[&str]) -> Result<Command> {
    parse(args.iter().map(OsString::from))
}

fn options(args: &[&str]) -> Options {
    match parsed(args) {
        Ok(Command::Run(options)) => *options,
        Ok(_) => panic!("autre commande : {args:?}"),
        Err(error) => panic!("{args:?} : {error}"),
    }
}

#[test]
fn every_option_is_read_in_any_order() {
    let separate = [
        "run", "-v", "--env", "Recette", "r.yml", "--var", "a=1", "--output", "o",
    ];
    let joined = [
        "run",
        "--var=a=1",
        "--output=o",
        "r.yml",
        "--env=Recette",
        "-v",
    ];
    for args in [&separate[..], &joined] {
        let found = options(args);
        assert_eq!(found.files, [PathBuf::from("r.yml")]);
        assert_eq!(found.environment.as_deref(), Some("Recette"));
        assert_eq!(found.variables, [("a".to_owned(), "1".to_owned())]);
        assert_eq!(found.output, Some("o".into()));
        assert!(found.is_verbose && !found.is_insecure && !found.fails_on_status);
    }
    let found = options(&["run", "--insecure", "--fail", "--", "-v"]);
    assert!(found.is_insecure && found.fails_on_status && !found.is_verbose);
    assert_eq!(found.files, [PathBuf::from("-v")]);
}

#[test]
fn a_series_has_its_own_options() {
    let args = [
        "run",
        "a",
        "b.yml",
        "--tags",
        "x, y",
        "--tags=z",
        "--exclude-tags",
        "lent",
        "--data",
        "d.csv",
        "--delay=250",
        "--parallel",
        "3",
        "--reporter-json",
        "r.json",
        "--reporter-html=r.html",
        "--reporter-details",
        "--bail",
        "--no-subfolders",
    ];
    let found = options(&args);
    assert_eq!(found.files, [PathBuf::from("a"), PathBuf::from("b.yml")]);
    let series = found.series;
    assert_eq!(series.filter.tags, ["x", "y", "z"]);
    assert_eq!(series.filter.without, ["lent"]);
    assert_eq!(series.data, Some("d.csv".into()));
    assert_eq!(series.delay, Duration::from_millis(250));
    assert_eq!(series.lanes, Some(3));
    let reports = [(Format::Json, "r.json"), (Format::Html, "r.html")];
    assert_eq!(
        series.reports,
        reports.map(|(one, path)| (one, path.into()))
    );
    assert!(series.has_details && series.bail && series.is_flat && series.is_asked());
    assert!(!options(&["run", "a", "--fail", "-v"]).series.is_asked());
}

/// Ce qui choisit parmi des requêtes, ou attend la suivante, ne fait rien pour une seule.
#[test]
fn an_option_without_effect_on_one_request_is_known() {
    let twice = ["--iteration-count", "2"];
    for (args, expected) in [
        (&["--tags", "a"][..], Some("--tags")),
        (
            &["--iteration-count", "2", "--no-subfolders"],
            Some("--no-subfolders"),
        ),
        (&["--reporter-json", "r", "--bail"], Some("--bail")),
        (&["--reporter-json", "r", "--delay", "5"], Some("--delay")),
        (&["--iteration-count", "1", "--bail"], Some("--bail")),
        (&["--iteration-count", "1", "--delay", "5"], Some("--delay")),
        (
            &["--iteration-count", "3", "--parallel", "3", "--delay", "5"],
            Some("--delay"),
        ),
        (
            &["--iteration-count", "4", "--parallel", "3", "--delay", "5"],
            None,
        ),
        (&["--data", "d.csv", "--delay", "5"], None),
        (&["--reporter-json", "r"], None),
        (&[&twice[..], &["--bail", "--delay", "5"]].concat(), None),
    ] {
        let found = options(&[&["run", "r.yml"], args].concat()).series;
        assert_eq!(found.idle(), expected, "{args:?}");
    }
}

#[test]
fn a_variable_keeps_its_value_whole() {
    let args = [
        "run",
        "r.yml",
        "--var",
        "url=http://h/?a=b",
        "--var",
        "vide=",
        "--var=a=--x",
    ];
    let found = options(&args).variables;
    let pairs = [("url", "http://h/?a=b"), ("vide", ""), ("a", "--x")];
    assert_eq!(
        found,
        pairs.map(|(name, value)| (name.to_owned(), value.to_owned()))
    );
}

#[test]
fn each_allowed_profile_has_its_server() {
    let args = [
        "run",
        "r.yml",
        "--allow-aws-profile",
        "default@https://s3.amazonaws.com:443",
        "--allow-aws-profile=ada@atelier@http://[::1]:4566",
    ];
    let found = options(&args).allowed_profiles;
    let found: Vec<_> = found.iter().map(|one| (&*one.name, &*one.host)).collect();
    let expected = [
        ("default", "https://s3.amazonaws.com:443"),
        ("ada@atelier", "http://[::1]:4566"),
    ];
    assert_eq!(found, expected);
}

#[test]
fn an_allowed_host_is_read_as_it_is_joined() {
    let args = [
        "run",
        "r.yml",
        "--allow-host",
        "https://API.test:443/a",
        "--allow-host=kerberos://ATELIER",
    ];
    let expected = ["https://api.test", "kerberos://ATELIER"];
    assert_eq!(options(&args).allowed_hosts, expected);
}

#[test]
fn an_allowed_vault_counts_once() {
    let args = [
        "run",
        "r.yml",
        "--allow-vault",
        "a b",
        "--allow-vault=c",
        "--allow-vault",
        "c",
    ];
    assert_eq!(options(&args).allowed_vaults, ["a b", "c"]);
}

#[test]
fn a_script_has_its_own_options() {
    let args = ["script", "--with", "r.json", "a.js", "--timeout", "0.5"];
    let Ok(Command::Script(options)) = parsed(&args) else {
        panic!("autre commande");
    };
    assert_eq!(options.file, PathBuf::from("a.js"));
    assert_eq!(options.setting, Some("r.json".into()));
    assert_eq!(options.timeout, Some(Duration::from_millis(500)));
    for (args, expected) in [
        (&["script"][..], "cli.no_file"),
        (&["script", "a.js", "b.js"], "cli.many_files"),
        (&["script", "a.js", "--env"], "cli.option name=--env"),
        (
            &["script", "a.js", "--with"],
            "cli.option_value name=--with",
        ),
        (
            &["script", "a.js", "--timeout", "0"],
            "cli.option_value name=--timeout",
        ),
    ] {
        let error = parsed(args).err();
        let error = error.unwrap_or_else(|| panic!("{args:?} accepté"));
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn an_unknown_command_gets_the_usage() {
    for args in [&[][..], &["envoyer"]] {
        let error = parsed(args).err();
        let code = error.map(|error| error.code);
        assert_eq!(code, Some(Code::CliUsage), "{args:?}");
    }
}

#[test]
fn a_misused_command_says_why_without_citing_a_value() {
    for (args, expected) in [
        (&["run"][..], "cli.no_file"),
        (
            &["run", "a.yml", "--jeton=s3cr3t"],
            "cli.option name=--jeton",
        ),
        (&["run", "a.yml", "-x"], "cli.option name=-x"),
        (&["run", "a.yml", "--env"], "cli.option_value name=--env"),
        (
            &["run", "a.yml", "--output="],
            "cli.option_value name=--output",
        ),
        (
            &["run", "a.yml", "--insecure=false"],
            "cli.option_alone name=--insecure",
        ),
        (
            &["run", "a.yml", "--fail=0"],
            "cli.option_alone name=--fail",
        ),
        (&["run", "a.yml", "-v=1"], "cli.option_alone name=-v"),
        (
            &["run", "a.yml", "--help=1"],
            "cli.option_alone name=--help",
        ),
        (&["run", "--=a.yml"], "cli.option_alone name=--"),
        (
            &["run", "a.yml", "--allow-aws-profile", "s3cr3t"],
            "cli.option_value name=--allow-aws-profile",
        ),
        (
            &["run", "a.yml", "--allow-aws-profile", "@s3cr3t:443"],
            "cli.option_value name=--allow-aws-profile",
        ),
        // Sans schéma, rien ne dit si l'accord vaut en clair.
        (
            &["run", "a.yml", "--allow-host", "s3cr3t:443"],
            "cli.option_value name=--allow-host",
        ),
        (&["run", "a.yml", "--var", "s3cr3t"], "cli.option_variable"),
        (&["run", "a.yml", "--var", "=s3cr3t"], "cli.option_variable"),
    ] {
        let error = parsed(args)
            .err()
            .unwrap_or_else(|| panic!("{args:?} accepté"));
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn a_misused_series_says_why() {
    for (args, expected) in [
        (&["run", "--bail"][..], "cli.no_file"),
        (
            &["run", "a", "--data", "d.csv", "--iteration-count", "2"],
            "cli.option_conflict name=--data other=--iteration-count",
        ),
        (
            &["run", "a", "--parallel", "2"],
            "cli.option_needs name=--parallel others=--iteration-count, --data",
        ),
        (
            &["run", "a", "--tests-only"],
            "cli.option_needs name=--tests-only others=--scripts",
        ),
        (
            &["run", "a", "--reporter-details"],
            "cli.option_needs name=--reporter-details others=--reporter-json, --reporter-junit, --reporter-html",
        ),
        (
            &["run", "a", "--iteration-count", "0"],
            "cli.option_number max=10000 min=1 name=--iteration-count",
        ),
        (
            &["run", "a", "--parallel", "21"],
            "cli.option_number max=20 min=1 name=--parallel",
        ),
        (
            &["run", "a", "--delay", "1.5"],
            "cli.option_number max=3600000 min=0 name=--delay",
        ),
        (
            &["run", "a", "--tags", " ,"],
            "cli.option_value name=--tags",
        ),
        (&["run", "a", "--data="], "cli.option_value name=--data"),
        (&["run", "a", "--bail=1"], "cli.option_alone name=--bail"),
    ] {
        let error = parsed(args).err();
        let error = error.unwrap_or_else(|| panic!("{args:?} accepté"));
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn help_can_be_asked_anywhere() {
    for args in [
        &["--help"][..],
        &["-h"],
        &["run", "--help"],
        &["run", "a", "b", "-h"],
        &["script", "a.js", "-h"],
    ] {
        assert!(matches!(parsed(args), Ok(Command::Help)), "{args:?}");
    }
}
