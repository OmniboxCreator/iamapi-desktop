//! Petits accès communs : méthode, URL, variante sélectionnée, lignes actives.

use super::*;

#[test]
fn displayed_method_and_url_depend_on_the_protocol() {
    let shown = |kind: &str, block: Value| {
        let request = request(&json!({"info": {"type": kind}, kind: block}));
        (
            request.kind().to_owned(),
            request.method().to_owned(),
            request.url().to_owned(),
        )
    };
    let row = |kind: &str, method: &str, url: &str| (kind.into(), method.into(), url.into());
    assert_eq!(
        shown("http", json!({"method": "PUT", "url": "/a"})),
        row("http", "PUT", "/a")
    );
    assert_eq!(
        shown("http", json!({"url": "/a"})),
        row("http", "GET", "/a")
    );
    assert_eq!(
        shown("graphql", json!({"url": "/g"})),
        row("graphql", "POST", "/g")
    );
    assert_eq!(
        shown("grpc", json!({"url": "g:1", "method": "/p.S/M"})),
        row("grpc", "/p.S/M", "g:1")
    );
    assert_eq!(
        shown("websocket", json!({"url": "ws://x"})),
        row("websocket", "", "ws://x")
    );
    assert_eq!(
        shown("mqtt", json!({"url": "mqtt://x"})),
        row("mqtt", "", "")
    );
}

#[test]
fn selected_variant_wins_then_the_first() {
    let body = |variants: Value| match http(json!({"body": variants})).body.selected() {
        Some(Body::Raw { data, .. }) => data.to_string(),
        other => panic!("{other:?}"),
    };
    let variant = |data: &str| json!({"title": "t", "body": {"type": "text", "data": data}});
    let mut chosen = variant("b");
    chosen["selected"] = json!(true);
    assert_eq!(body(json!([variant("a"), chosen])), "b");
    assert_eq!(body(json!([variant("a"), variant("b")])), "a");
    assert_eq!(body(json!({"type": "text", "data": "seul"})), "seul");
}

#[test]
fn no_body_means_nothing_selected() {
    for http in [
        http(json!({})),
        http(json!({"body": []})),
        http(json!({"body": {"type": "none"}})),
    ] {
        assert_eq!(http.body.selected(), None);
        assert_eq!(http, Http::default());
    }
}

#[test]
fn only_the_selected_file_is_sent() {
    let file =
        |selected: bool| json!({"filePath": "a.bin", "contentType": "", "selected": selected});
    let body = |files: Value| http(json!({"body": {"type": "file", "data": files}})).body;
    let chosen = body(json!([{"filePath": "b.bin"}, file(true)]));
    let path = chosen
        .selected()
        .and_then(Body::selected_file)
        .map(|f| f.file_path.to_string());
    assert_eq!(path.as_deref(), Some("a.bin"));
    // Comme Bruno : aucun fichier coché, aucun fichier envoyé.
    let none = body(json!([file(false)]));
    assert_eq!(none.selected().and_then(Body::selected_file), None);
}

#[test]
fn disabled_lines_are_skipped() {
    let headers = http(json!({"headers": [
        {"name": "a", "value": "1"},
        {"name": "b", "value": "2", "disabled": true},
        {"name": "c", "value": "3", "disabled": false}
    ]}))
    .headers;
    assert_eq!(
        active(&headers).map(|h| &*h.name).collect::<Vec<_>>(),
        ["a", "c"]
    );
}

#[test]
fn unknown_actions_keep_their_disabled_flag() {
    let source = json!({"info": {"type": "http"}, "runtime": {"actions": [
        {"type": "futur", "disabled": true}, {"type": "futur"}
    ]}});
    assert_eq!(active(&request(&source).runtime.actions).count(), 1);
}
