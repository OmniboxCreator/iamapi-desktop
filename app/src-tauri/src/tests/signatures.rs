//! Signatures écrites par une collection : calculées à l'envoi depuis l'application.

use super::bench::*;
use super::servers::*;
use super::shots::*;

const MANIFEST: &str = "opencollection: 1.0.0\ninfo:\n  name: Essai\n";

#[test]
fn signatures_of_a_request_are_sent_and_announced() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let url = server.at("/r");
    let file = |auth: &str| format!("{}  auth:\n{auth}", request("GET", &url, ""));
    let aws = file(
        "    type: awsv4\n    accessKeyId: AKIAEXEMPLE\n    secretAccessKey: sentinelle-aws\n    service: execute-api\n    region: eu-west-3\n",
    );
    let wsse = file("    type: wsse\n    username: moi\n    password: sentinelle-wsse\n");
    let missing = file("    type: awsv4\n    accessKeyId: AKIAEXEMPLE\n");
    let collection = bench.open_with(&[
        ("opencollection.yml", MANIFEST),
        ("aws.yml", &aws),
        ("wsse.yml", &wsse),
        ("vide.yml", &missing),
    ]);

    let cases = [
        (
            "aws.yml",
            "authorization: aws4-hmac-sha256 credential=akiaexemple/",
        ),
        ("wsse.yml", "x-wsse: usernametoken username=\"moi\""),
    ];
    for (name, wanted) in cases {
        let doc = bench.doc(&collection, name);
        let shown = format!("{:?}", bench.preview(&doc, None).unwrap().headers);
        assert!(!shown.contains("sentinelle"), "{shown}");
        assert_eq!(bench.send(&doc).unwrap().status, 200);
        let got = server.next().to_lowercase();
        assert!(got.contains(wanted), "{got}");
        assert!(!got.contains("sentinelle"), "{got}");
    }

    let refused = bench.send(&bench.doc(&collection, "vide.yml")).unwrap_err();
    assert_eq!(refused.code, "signatures.missing");
    assert_eq!(refused.params["field"], "secretAccessKey");
}

/// Refusé, rien ne part ; accepté, la question ne revient plus, et le profil est cherché sur le poste.
#[test]
fn a_profile_of_this_computer_signs_only_for_an_accepted_server() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let auth = "  auth:\n    type: awsv4\n    profileName: iamapi-essai-absent\n    service: s3\n    region: eu-west-3\n";
    let file = request("GET", &server.at("/r"), auth);
    let collection = bench.open_with(&[("opencollection.yml", MANIFEST), ("r.yml", &file)]);
    let doc = bench.doc(&collection, "r.yml");
    let host = format!("http://127.0.0.1:{}", server.port);
    let questions = || std::mem::take(&mut *bench.desk.questions.lock().unwrap());

    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(refused.code, "ui.profile_refused");
    assert_eq!(refused.params["host"], host);
    assert!(questions().concat().contains("iamapi-essai-absent"));

    *bench.desk.accepts.lock().unwrap() = true;
    for asked in [1, 0] {
        // Le profil n'existe pas : la signature est permise, et s'arrête là.
        let code = bench.send(&doc).unwrap_err().code;
        assert!(code.starts_with("signatures.aws_"), "{code}");
        assert_ne!(code, "signatures.aws_unconfirmed");
        assert_eq!(questions().len(), asked);
    }
    assert!(server.got_nothing());
}
