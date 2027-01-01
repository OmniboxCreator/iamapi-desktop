//! Commandes appelées par la webview : une ligne chacune, dans l'ordre d'`app/src/lib/api/index.ts`.
//!
//! La macro écrit l'enveloppe `#[tauri::command]`. Toute commande s'exécute donc sur un fil de travail (docs/05,
//! « Fils et pile ») : aucune ne peut l'oublier, ni bloquer l'affichage en attendant un disque ou le trousseau. Les exceptions,
//! `#[waits]`, attendent un serveur.

use crate::api::*;
use crate::shell::Shell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::ipc::Invoke;
use tauri::{State, async_runtime};

macro_rules! commands {
    ($($(#[$how:ident])? $name:ident($($arg:ident: $type:ty),*) -> $out:ty;)*) => {
        $(
            #[tauri::command]
            #[allow(clippy::too_many_arguments, reason = "signature d'index.ts, un argument par champ")]
            async fn $name(shell: State<'_, Arc<Shell>>, $($arg: $type),*) -> Result<$out, Failure> {
                run!($($how)? shell.$name($($arg),*))
            }
        )*

        pub fn handler() -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
            tauri::generate_handler![
                start,
                #[cfg(essai)]
                crate::trial::essai_note,
                $($name),*
            ]
        }

        #[cfg(test)]
        pub const NAMES: &[&str] = &["start", $(stringify!($name)),*];

        /// Signatures telles que TypeScript les écrirait.
        #[cfg(test)]
        pub fn signatures(config: &ts_rs::Config) -> Vec<String> {
            use ts_rs::TS;
            vec![$({
                let args: Vec<String> =
                    vec![$(format!("{}: {}", camel(stringify!($arg)), <$type as TS>::name(config))),*];
                let args = match args.is_empty() {
                    true => String::new(),
                    false => format!("args: {{ {} }}", args.join("; ")),
                };
                let out = match stringify!($out) {
                    "()" => "void".to_owned(),
                    _ => <$out as TS>::name(config),
                };
                format!("{}({args}): Promise<{out}>", camel(stringify!($name)))
            }),*]
        }

        #[cfg(test)]
        pub fn visit(visitor: &mut impl ts_rs::TypeVisitor) {
            use ts_rs::TS;
            $(
                $(<$type as TS>::visit_generics(visitor); visitor.visit::<$type>();)*
                <$out as TS>::visit_generics(visitor);
                visitor.visit::<$out>();
            )*
        }
    };
}

/// `#[waits]` : la commande attend un serveur. Elle reste sur l'exécuteur, et confie elle-même le reste à un fil de travail.
macro_rules! run {
    (waits $shell:ident.$name:ident($($arg:ident),*)) => {
        Arc::clone(&$shell).$name($($arg),*).await
    };
    ($shell:ident.$name:ident($($arg:ident),*)) => {
        on_worker(&$shell, move |shell| shell.$name($($arg),*)).await
    };
}

commands! {
    app_ready() -> ();
    app_quit(rank: u32) -> ();
    session_save(session: Session) -> ();
    settings_save(settings: Settings, proxy_password: Option<String>) -> Settings;
    proxy_script_pick() -> Option<String>;
    certificate_pick() -> Option<String>;
    support_open(github: bool) -> ();
    #[waits] update_check() -> Option<String>;
    releases_open() -> ();
    example_plan() -> ImportPlan;
    clipboard_write(text: String, sensitive: bool) -> ();
    data_folder() -> String;
    error_log(message: String) -> ();

    collection_open() -> Option<Collection>;
    collection_create(name: String) -> Option<Collection>;
    collection_retry(collection: CollectionId) -> ();
    collection_close(collection: CollectionId) -> ();
    collection_identify(collection: CollectionId, answer: CopyAnswer) -> Collection;
    collection_reclaim(collection: CollectionId, take: bool) -> Collection;
    collection_tree(collection: CollectionId) -> Vec<TreeNode>;
    environment_select(collection: CollectionId, environment: Option<RelPath>) -> ();
    environment_protect(collection: CollectionId, environment: RelPath, protected: bool) -> ();

    item_create(collection: CollectionId, parent: RelPath, after: Option<RelPath>, kind: NewItem, name: String) -> RelPath;
    item_rename(collection: CollectionId, path: RelPath, name: String) -> RelPath;
    item_duplicate(collection: CollectionId, path: RelPath) -> RelPath;
    item_move(collection: CollectionId, path: RelPath, parent: RelPath, after: Option<RelPath>) -> RelPath;
    item_trash(collection: CollectionId, path: RelPath, forget_secrets: bool) -> ();

    doc_open(collection: CollectionId, path: RelPath) -> Doc;
    doc_new(collection: Option<CollectionId>) -> Doc;
    doc_read(doc: DocId) -> Doc;
    doc_draft(doc: DocId, revision: u32, base: Option<String>, content: Content) -> Draft;
    doc_save(doc: DocId, revision: u32, rewrite: bool) -> Doc;
    doc_save_as(doc: DocId, revision: u32, collection: CollectionId, parent: RelPath, name: String) -> Doc;
    doc_compare(doc: DocId, reveal: bool) -> Comparison;
    doc_keep(doc: DocId) -> Doc;
    doc_revert(doc: DocId) -> Doc;
    doc_as_text(doc: DocId) -> Doc;
    doc_as_form(doc: DocId) -> Doc;
    doc_verify_tls(doc: DocId, revision: u32, verify: bool) -> ();
    doc_close(doc: DocId) -> ();

    body_format(text: String, kind: BodySyntax) -> String;

    request_preview(doc: DocId, revision: u32, environment: Option<RelPath>, answers: Vec<(String, String)>) -> Preview;
    settings_inherited(doc: DocId) -> InheritedSettings;
    files_pick(doc: DocId, many: bool, certificate: bool) -> Vec<String>;
    files_allow(doc: DocId, revision: u32) -> bool;
    scripts_allow(collection: CollectionId, modules: bool) -> bool;
    scripts_forget(collection: CollectionId, modules: bool) -> ();
    secret_servers(collection: CollectionId) -> Vec<AllowedServer>;
    server_revoke(collection: CollectionId, rank: u32, shown: AllowedServer) -> ();
    files_forget(collection: CollectionId, file: u32, certificate: bool) -> ();
    proxy_allow(doc: DocId, revision: u32) -> bool;

    variables_list(doc: DocId) -> Vec<Variable>;
    variable_save(doc: DocId, target: VariableTarget, name: String, value: String, secret: bool, field: Option<String>) -> ();
    secret_reveal(doc: DocId, name: String) -> String;
    secret_copy(doc: DocId, name: String) -> ();
    secret_forget(doc: DocId, target: VariableTarget, name: String) -> ();
    vault_unlock(passphrase: String) -> ();
    token_read(doc: DocId) -> Token;
    #[waits] token_fetch(doc: DocId, revision: u32, environment: Option<RelPath>, send: SendId, confirmed: Vec<Write>) -> Token;
    token_forget(doc: DocId) -> ();
    authorization_copy(send: SendId) -> ();

    #[waits] request_send(doc: DocId, revision: u32, environment: Option<RelPath>, send: SendId, confirmed: Vec<Write>, insecure: bool, allow_missing: bool, scripts: bool, answers: Vec<(String, String)>) -> Exchange;
    send_cancel(send: SendId) -> ();
    send_answer(send: SendId, values: Option<Vec<String>>) -> ();

    series_items(doc: DocId) -> SeriesContent;
    series_data_pick(doc: DocId) -> Option<SeriesData>;
    series_data_forget(doc: DocId) -> ();
    #[waits] series_start(doc: DocId, environment: Option<RelPath>, send: SendId, order: SeriesOrder) -> SeriesSummary;
    series_exchange(doc: DocId, rank: u32) -> Option<Exchange>;
    series_report(doc: DocId, format: ReportFormat, details: bool) -> bool;

    response_view(response: ResponseId, format: ResponseFormat, reveal: bool, columns: usize) -> ResponseView;
    response_rows(view: ViewId, from: usize, count: usize) -> Vec<Row>;
    response_fold(view: ViewId, row: usize) -> usize;
    response_search(view: ViewId, query: String, index: i64) -> Option<Match>;
    response_copy(view: ViewId, range: Option<Passage>) -> ();
    response_save(response: ResponseId) -> bool;
    response_open_html(response: ResponseId) -> ();
    response_open_page(response: ResponseId) -> ();
    response_reveal_headers(response: ResponseId) -> Vec<Header>;
    response_reopen(response: ResponseId, doc: DocId) -> ();
    response_clear(response: ResponseId) -> ();

    cookies_list(collection: Option<CollectionId>) -> Vec<Cookie>;
    cookie_reveal(collection: Option<CollectionId>, key: CookieKey) -> String;
    cookie_save(collection: Option<CollectionId>, cookie: Cookie, replaces: Option<CookieKey>) -> ();
    cookies_delete(collection: Option<CollectionId>, keys: Vec<CookieKey>) -> ();

    curl_open(text: String, collection: Option<CollectionId>) -> CurlImport;
    import_pick(collection: Option<CollectionId>, parent: RelPath) -> Option<ImportPlan>;
    import_place(plan: ImportId, collection: Option<CollectionId>, parent: RelPath, name: String) -> ImportPlan;
    import_apply(plan: ImportId) -> Option<ImportResult>;
    import_undo(plan: ImportId) -> Vec<RelPath>;
}

/// À part : elle reçoit le canal des événements.
#[tauri::command]
async fn start(
    webview: tauri::Webview,
    shell: State<'_, Arc<Shell>>,
    events: String,
) -> Result<Startup, Failure> {
    let callback = events.strip_prefix("__CHANNEL__:");
    let callback = callback.and_then(|id| id.parse::<u32>().ok());
    let callback = callback.ok_or_else(|| Failure::internal("canal illisible"))?;
    on_worker(&shell, move |shell| {
        let sent = AtomicU64::new(0);
        shell.start(Box::new(move |event| {
            let Ok(message) = serde_json::to_string(&event) else {
                return;
            };
            let index = sent.fetch_add(1, Ordering::Relaxed);
            // Ce que fait `Channel::send` d'un petit message. Un gros, il le range dans une file que toute webview peut lire, même sans
            // aucun droit : la page d'un script y prendrait ce qui est destiné à l'interface. Échoue quand la fenêtre se ferme.
            let _ = webview.eval(format!(
                "window.__TAURI_INTERNALS__.runCallback({callback}, {{ message: {message}, index: {index} }})"
            ));
        }))
    })
    .await
}

async fn on_worker<T: Send + 'static>(
    shell: &Arc<Shell>,
    work: impl FnOnce(Arc<Shell>) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let shell = Arc::clone(shell);
    let done = async_runtime::spawn_blocking(move || work(shell)).await;
    done.unwrap_or_else(|_| Err(Failure::internal("commande interrompue")))
}

#[cfg(test)]
pub fn camel(snake: &str) -> String {
    let mut parts = snake.split('_');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |name, part| {
        name + part[..1].to_uppercase().as_str() + &part[1..]
    })
}
