// Ce que les écrans connaissent du cœur. Contrat et raisons : docs/06-interface.md.
// Deux réalisations : `tauri.ts` (commandes Rust) et `fake.ts` (faux cœur, développement et tests).

import type {
  AllowedServer,
  AppEvent,
  Collection,
  CollectionId,
  Comparison,
  Content,
  Cookie,
  CookieKey,
  CopyAnswer,
  CurlImport,
  Doc,
  DocId,
  Draft,
  Exchange,
  Header,
  ImportId,
  ImportPlan,
  ImportResult,
  InheritedSettings,
  Match,
  NewItem,
  Preview,
  RelPath,
  ReportFormat,
  ResponseFormat,
  ResponseId,
  ResponseView,
  Row,
  RowPlace,
  SendId,
  SeriesContent,
  SeriesData,
  SeriesOrder,
  SeriesSummary,
  Session,
  Settings,
  Startup,
  Token,
  TreeNode,
  Variable,
  VariableTarget,
  ViewId,
  Write,
} from './types'

export type * from './types'

export interface Api extends Commands {
  /** À appeler une fois, en premier. Rend vite : les collections arrivent ensuite, par événements. */
  start(onEvent: (event: AppEvent) => void): Promise<Startup>
  /** Adresse à mettre dans `<img src>`, pour une réponse dont `body` vaut `image`. */
  responseImageUrl(response: ResponseId): string
}

/**
 * Une méthode par commande Rust, de même nom (`docSave` : `doc_save`) et aux mêmes arguments. Un échec
 * rejette la promesse avec un `Failure`. Un dialogue refermé sans choix rend `null`, `false` ou une liste vide.
 */
export interface Commands {
  // ---- Application

  /** Première image affichée : confirme le niveau de rendu choisi sous Linux. */
  appReady(): Promise<void>
  /** Répond à l'événement `closing`. Sans réponse au bout de 2 s, Rust demande s'il faut fermer quand même. Efface les réponses. */
  appQuit(args: { rank: number }): Promise<void>
  sessionSave(args: { session: Session }): Promise<void>
  /** `proxyPassword` : `null` pour ne rien changer, vide pour l'oublier. */
  settingsSave(args: { settings: Settings; proxyPassword: string | null }): Promise<Settings>
  /** Fichier choisi pour `ProxySettings.script`. Rien n'est enregistré. */
  proxyScriptPick(): Promise<string | null>
  /** Fichier d'un certificat, d'une clé ou d'une autorité des réglages. Rien n'est enregistré. */
  certificatePick(): Promise<string | null>
  supportOpen(args: { github: boolean }): Promise<void>
  /** Seulement sur clic. Null si aucune version plus récente n'est publiée. */
  updateCheck(): Promise<string | null>
  releasesOpen(): Promise<void>
  examplePlan(): Promise<ImportPlan>
  /**
   * Seule voie vers le presse-papiers, événement `copy` compris. Rust interdit toujours la copie en ligne de Windows,
   * et l'historique si le texte porte un secret connu ou si `sensitive`.
   */
  clipboardWrite(args: { text: string; sensitive: boolean }): Promise<void>
  /** Dossier des données de ce poste, à afficher : réglages, session, brouillons, coffre. */
  dataFolder(): Promise<string>
  /** Erreur JavaScript inattendue, écrite dans le journal local. */
  errorLog(args: { message: string }): Promise<void>

  // ---- Collections et environnements

  /** Ouvre le dialogue du système. */
  collectionOpen(): Promise<Collection | null>
  /** Ouvre le dialogue du système pour choisir où créer le dossier. */
  collectionCreate(args: { name: string }): Promise<Collection | null>
  collectionRetry(args: { collection: CollectionId }): Promise<void>
  /** Ne touche à aucun fichier. Fermer d'abord ses documents : `ui.collection_has_drafts` s'il reste un brouillon. */
  collectionClose(args: { collection: CollectionId }): Promise<void>
  /** Répond à la question posée par l'état `copied`. */
  collectionIdentify(args: { collection: CollectionId; answer: CopyAnswer }): Promise<Collection>
  /**
   * Répond à l'état `renewed`. `take` : recopie ces secrets sous la nouvelle identité, sans remplacer une valeur saisie
   * depuis. Sinon ils restent au coffre, et ce poste ne repose plus la question.
   */
  collectionReclaim(args: { collection: CollectionId; take: boolean }): Promise<Collection>
  collectionTree(args: { collection: CollectionId }): Promise<Array<TreeNode>>
  environmentSelect(args: { collection: CollectionId; environment: RelPath | null }): Promise<void>
  environmentProtect(args: { collection: CollectionId; environment: RelPath; protected: boolean }): Promise<void>

  // ---- Arbre : le nom et l'ordre ne se changent qu'ici, jamais par un brouillon

  /**
   * Placé après `after`, sinon en fin de dossier. Un environnement ignore `parent` et `after` ; si son nom est déjà pris,
   * il change avec celui du fichier (`Recette (2)`), ici comme en le renommant ou en le dupliquant. Ce poste ne peut pas noter
   * le geste : `ui.gesture_refused`, et rien n'a changé.
   */
  itemCreate(args: {
    collection: CollectionId
    parent: RelPath
    after: RelPath | null
    kind: NewItem
    name: string
  }): Promise<RelPath>
  /** `path` vide : change le nom de la collection dans son fichier, pas celui du dossier. */
  itemRename(args: { collection: CollectionId; path: RelPath; name: string }): Promise<RelPath>
  /** Ses secrets ne sont pas copiés : la copie d'un environnement vise souvent un autre serveur. */
  itemDuplicate(args: { collection: CollectionId; path: RelPath }): Promise<RelPath>
  /** `after` : `null` pour la première place. */
  itemMove(args: {
    collection: CollectionId
    path: RelPath
    parent: RelPath
    after: RelPath | null
  }): Promise<RelPath>
  /**
   * Corbeille du système. Efface aussi les brouillons concernés : demander avant. Rust oublie ces documents ; il reste à
   * fermer leurs onglets, `docClose` n'y fait plus rien. `store.no_trash` : rien n'a disparu.
   */
  itemTrash(args: { collection: CollectionId; path: RelPath; forgetSecrets: boolean }): Promise<void>

  // ---- Documents

  /** Déjà ouvert : rend le même document, avec son brouillon. */
  docOpen(args: { collection: CollectionId; path: RelPath }): Promise<Doc>
  /** Requête « Sans titre », sans fichier jusqu'à `docSaveAs`. */
  docNew(args: { collection: CollectionId | null }): Promise<Doc>
  /** Contenu d'un onglet retrouvé au démarrage. `ui.doc_gone` : fichier perdu, rien à garder, l'onglet est à fermer. */
  docRead(args: { doc: DocId }): Promise<Doc>
  /**
   * Confie le brouillon. Une révision déjà dépassée est ignorée. Une valeur en clair dans un champ sensible reste
   * en mémoire, sans être écrite sur le disque. `base` : celle du `Doc` dont part ce contenu ; si le fichier a
   * changé depuis, l'état rendu est `conflict`.
   */
  docDraft(args: { doc: DocId; revision: number; base: string | null; content: Content }): Promise<Draft>
  /**
   * Écrit le brouillon, dans la forme où il est (texte ou objet). Rend l'état `conflict`, sans rien écrire, si le
   * fichier a changé. État `deleted` : recrée le fichier, demander avant ; `ui.parent_missing` si son dossier a
   * disparu aussi, et `docSaveAs` prend le relais. Rejette `store.missing`, sans rien écrire, si la webview n'a pas encore
   * reçu cet état : `docChanged` le dit alors, et l'appel suivant recrée. Refuse
   * `ui.secret_in_clear` : une valeur en clair dans un champ sensible.
   * `rewrite` : réécrire tout le fichier, après le refus `yaml.not_reproduced` et l'accord de l'utilisateur.
   */
  docSave(args: { doc: DocId; revision: number; rewrite: boolean }): Promise<Doc>
  /**
   * Premier enregistrement, ou document `deleted` à ranger ailleurs. Ses secrets suivent. Refuse toute valeur en clair d'un
   * champ sensible, même si l'ancien fichier la portait : le nouveau peut être dans un autre dépôt.
   */
  docSaveAs(args: {
    doc: DocId
    revision: number
    collection: CollectionId
    parent: RelPath
    name: string
  }): Promise<Doc>
  /** `reveal` : textes bruts, sans masquage, sur geste explicite. */
  docCompare(args: { doc: DocId; reveal: boolean }): Promise<Comparison>
  /** Conflit : garder le brouillon, qui part désormais de la version du disque. N'écrit rien. */
  docKeep(args: { doc: DocId }): Promise<Doc>
  /**
   * Abandonner le brouillon et relire le fichier. Disparu : rejette `store.missing`, le brouillon reste, et `docChanged` dit
   * `deleted`.
   */
  docRevert(args: { doc: DocId }): Promise<Doc>
  /** Passer au texte YAML complet, sans masquage : geste explicite de l'utilisateur. */
  docAsText(args: { doc: DocId }): Promise<Doc>
  /** Revenir au formulaire. Rejette avec l'erreur YAML, ligne et colonne, si le texte ne se lit pas. */
  docAsForm(args: { doc: DocId }): Promise<Doc>
  /**
   * Contrôler ou non le certificat du serveur que montre l'aperçu (`Preview.verifyTls`) : cet hôte et ce port, pour cette requête.
   * Un autre environnement en vise un autre, qui reste contrôlé. Gardé sur ce poste, jamais dans le fichier. Rejette tant que
   * l'adresse n'est pas complète.
   */
  docVerifyTls(args: { doc: DocId; revision: number; verify: boolean }): Promise<void>
  /** Efface le brouillon, et les secrets d'un document jamais enregistré : demander avant. */
  docClose(args: { doc: DocId }): Promise<void>

  // ---- Préparer une requête

  /** Les nombres et les `{{…}}` ressortent intacts. Rejette avec `convert.syntax`, comme `Preview.bodyFailure`. */
  bodyFormat(args: { text: string; kind: 'json' | 'xml' }): Promise<string>
  /** `environment` : celui que montre l'écran. `ui.environment_changed` si ce n'est pas l'actif. */
  requestPreview(args: { doc: DocId; revision: number; environment: RelPath | null; answers: Array<[string, string]> }): Promise<Preview>
  /**
   * Ce que ce document (requête, dossier ou collection) reçoit des niveaux au-dessus de lui, puis de l'application, qu'il
   * écrive lui-même ces réglages ou non.
   */
  settingsInherited(args: { doc: DocId }): Promise<InheritedSettings>
  /**
   * Dialogue du système. Chemins relatifs à la collection si possible, à écrire tels quels dans le document. Chaque
   * fichier choisi est autorisé, lui seul, jamais son dossier. `request.file_data` : il est dans le dossier de données.
   */
  filesPick(args: { doc: DocId; many: boolean; certificate: boolean }): Promise<Array<string>>
  /** Après `request.file_outside` : question du système, posée par Rust. Vrai si ce fichier est autorisé. */
  filesAllow(args: { doc: DocId; revision: number }): Promise<boolean>
  /**
   * Question du système, posée par Rust : jouer les scripts de cette collection, et avec `modules` leur laisser lire ses fichiers.
   * Vrai si l'utilisateur accepte. `collectionChanged` dit l'accord en cours.
   */
  scriptsAllow(args: { collection: CollectionId; modules: boolean }): Promise<boolean>
  /** Retire cet accord et oublie les variables écrites par les scripts. `modules` : retire seulement la lecture des fichiers. */
  scriptsForget(args: { collection: CollectionId; modules: boolean }): Promise<void>
  /** Serveurs acceptés pour la collection entière, puis pour chaque secret. Aucune valeur du coffre. */
  secretServers(args: { collection: CollectionId }): Promise<Array<AllowedServer>>
  /** `rank` et `shown` : la ligne affichée. `ui.doc_stale` si elle a changé depuis. */
  serverRevoke(args: { collection: CollectionId; rank: number; shown: AllowedServer }): Promise<void>
  /** Retire un accord. `file` : rang dans `Collection.allowedFiles`. */
  filesForget(args: { collection: CollectionId; file: number; certificate: boolean }): Promise<void>
  /**
   * Après `ui.proxy_unconfirmed` : question du système, posée par Rust, sur le proxy écrit par la collection, dont l'hôte
   * est celui qui sera joint (`ProxyUse.address`). Un hôte que l'analyseur d'adresses refuse l'est avant toute question.
   */
  proxyAllow(args: { doc: DocId; revision: number }): Promise<boolean>

  // ---- Variables, secrets, jetons

  /**
   * Variables visibles depuis ce document, une ligne par nom, la plus forte. Dossier ou collection : ce que verrait une
   * requête posée là. Environnement : les siennes, celles de ses parents (`extends`) et de la collection, qu'il soit
   * l'actif ou non ; un parent absent ou une boucle rejette avec `run.environment_parent` ou `run.environment_cycle`.
   */
  variablesList(args: { doc: DocId }): Promise<Array<Variable>>
  /**
   * Déclare la variable dans la cible et range sa valeur, dans le coffre si `secret`. Avec la cible `null`,
   * l'interface écrit elle-même la déclaration dans son brouillon : seul le coffre change ici. Rust impose le coffre
   * si la variable est déjà déclarée secrète, ou si `field`, pointeur du champ d'où vient la valeur, est sensible.
   * De deux lignes du même nom, une seule change, celle que le cœur emploie ; une ligne décochée, jamais.
   * En cas d'échec, garder la valeur dans le champ : Rust ne l'a pas retenue.
   */
  variableSave(args: {
    doc: DocId
    target: VariableTarget
    name: string
    value: string
    secret: boolean
    field: string | null
  }): Promise<void>
  /** Geste explicite. `name` : une variable, ou le `$masked:…` d'une valeur écrite en clair. */
  secretReveal(args: { doc: DocId; name: string }): Promise<string>
  /** Met la valeur au presse-papiers sans qu'elle passe par la webview. */
  secretCopy(args: { doc: DocId; name: string }): Promise<void>
  /** Retire la valeur du coffre. La déclaration reste. */
  secretForget(args: { doc: DocId; target: VariableTarget; name: string }): Promise<void>
  /** Le nouvel état arrive par `vaultChanged`. Un trousseau en panne est d'abord interrogé de nouveau : phrase vide, lui seul. */
  vaultUnlock(args: { passphrase: string }): Promise<void>
  /** Dossier ou collection, pour les trois commandes : le jeton qu'emploierait une requête posée là, qui en hérite. */
  tokenRead(args: { doc: DocId }): Promise<Token>
  /**
   * Demande un jeton sans envoyer la requête. Peut ouvrir le navigateur du système ; `sendCancel` l'arrête. `confirmed` : comme
   * pour `requestSend`, ce que l'utilisateur a accepté de `Token.writes`.
   */
  tokenFetch(args: { doc: DocId; revision: number; environment: RelPath | null; send: SendId; confirmed: Array<Write> }): Promise<Token>
  tokenForget(args: { doc: DocId }): Promise<void>
  /**
   * Pendant la phase `authorize` de cet envoi ou de cette demande : met au presse-papiers l'adresse ouverte dans le
   * navigateur, sans qu'elle passe par la webview. Elle porte `state` et, si PKCE est `plain`, le vérificateur lui-même.
   */
  authorizationCopy(args: { send: SendId }): Promise<void>

  // ---- Envoyer

  /**
   * Envoie le brouillon, tel qu'il est à `revision`, avec l'environnement que montre l'écran : Rust refuse
   * `ui.environment_changed` si ce n'est pas l'actif, `ui.doc_stale` si un dossier, la collection ou l'environnement dont il dépend
   * vient de changer sur le disque : l'aperçu montrait autre chose, et `variablesChanged` le refait.
   * - `confirmed` : ce que l'utilisateur a accepté d'écrire dans cet environnement protégé, tel que `Preview.writes` le disait.
   *   Vide : `ui.environment_protected`. Si autre chose partirait, demande de jeton comprise, `ui.doc_stale`.
   * - `insecure` : après une erreur `net.tls_*` de ce document, ne pas contrôler le certificat du serveur qu'elle
   *   cite, cette fois seulement. Tout autre serveur (jetons, redirection) reste contrôlé.
   * - `allowMissing` : laisser `{{nom}}` à la place des variables sans valeur.
   */
  requestSend(args: {
    doc: DocId
    revision: number
    environment: RelPath | null
    send: SendId
    confirmed: Array<Write>
    insecure: boolean
    allowMissing: boolean
    /** Ce que montre l'écran : les scripts de la collection jouent, ou non. Si l'accord dit autre chose, `ui.doc_stale`. */
    scripts: boolean
    answers: Array<[string, string]>
  }): Promise<Exchange>
  /**
   * La promesse de l'envoi est rejetée avec `ui.cancelled`. Deux commandes peuvent se croiser : Rust retient un
   * identifiant annulé avant d'être connu, et refuse alors l'envoi à son arrivée.
   */
  sendCancel(args: { send: SendId }): Promise<void>
  /** Une valeur par nom de `sendQuestion`, dans l'ordre. `null` : l'utilisateur renonce, et l'envoi est rejeté avec `ui.cancelled`. */
  sendAnswer(args: { send: SendId; values: Array<string> | null }): Promise<void>

  // ---- Exécuter un dossier ou une collection : `doc` est le sien

  /** Requêtes du dossier et de ses sous-dossiers, brouillons compris ; et ce qui n'en est pas. */
  seriesItems(args: { doc: DocId }): Promise<SeriesContent>
  /** Dialogue du système. `null` : renoncé. Rust garde les lignes, la webview n'en reçoit qu'un aperçu. */
  seriesDataPick(args: { doc: DocId }): Promise<SeriesData | null>
  seriesDataForget(args: { doc: DocId }): Promise<void>
  /** Attend la fin. Chaque requête finie arrive par `seriesEntry`. `sendCancel` l'arrête : elle rend alors son bilan, `stop` dit pourquoi. */
  seriesStart(args: { doc: DocId; environment: RelPath | null; send: SendId; order: SeriesOrder }): Promise<SeriesSummary>
  /** Réponse d'une requête de la dernière série de ce document, dans la vue habituelle. `null` : plus gardée. */
  seriesExchange(args: { doc: DocId; rank: number }): Promise<Exchange | null>
  /** Dialogue du système. Faux : renoncé. `details` : en-têtes et corps, masqués. */
  seriesReport(args: { doc: DocId; format: ReportFormat; details: boolean }): Promise<boolean>

  // ---- Lire une réponse

  /**
   * `reveal` : sans masquage, sur geste explicite ; cette vue disparaît dès qu'une autre est demandée. `columns` :
   * caractères qui tiennent dans le volet, longueur des rangées d'une ligne coupée (de 40 à 400). Une vue déjà construite
   * garde la sienne. Rust peut l'effacer pour faire de la place (`ui.view_invalid` à la lecture) : la redemander.
   */
  responseView(args: { response: ResponseId; format: ResponseFormat; reveal: boolean; columns: number }): Promise<ResponseView>
  /** Au plus 1 Mio par appel : redemander la suite si la liste est plus courte que `count`. */
  responseRows(args: { view: ViewId; from: number; count: number }): Promise<Array<Row>>
  /** Replie ou déplie. Rend le nouveau nombre de rangées. */
  responseFold(args: { view: ViewId; row: number }): Promise<number>
  /**
   * `index` : rang voulu, ramené dans les bornes. `null` : rien trouvé. Une seule recherche à la fois dans une vue : la suivante
   * arrête celle-ci, `ui.cancelled`. Elles peuvent arriver à Rust dans le désordre : si c'est encore la dernière demandée, la
   * redemander.
   */
  responseSearch(args: { view: ViewId; query: string; index: number }): Promise<Match | null>
  /**
   * Copie un passage de la vue, masques compris ; `null` : toute la vue. Les rangées d'une même ligne se rejoignent sans
   * saut, et un passage replié est copié en entier.
   */
  responseCopy(args: { view: ViewId; range: { from: RowPlace; to: RowPlace } | null }): Promise<void>
  /** Dialogue du système, puis octets exacts du serveur, sans masquage. */
  responseSave(args: { response: ResponseId }): Promise<boolean>
  /** Aperçu dans une fenêtre isolée, sans script ni réseau. */
  responseOpenHtml(args: { response: ResponseId }): Promise<void>
  /** Page que les scripts ont préparée, si `Exchange.page`. Un fichier d'ailleurs demande l'accord de son serveur. */
  responseOpenPage(args: { response: ResponseId }): Promise<void>
  /** En-têtes sans masquage : geste explicite. */
  responseRevealHeaders(args: { response: ResponseId }): Promise<Array<Header>>
  /** L'onglet de `doc` montre cet envoi passé : Rust garde sa réponse tant qu'il est ouvert, ou n'en reçoit pas d'autre. */
  responseReopen(args: { response: ResponseId; doc: DocId }): Promise<void>
  responseClear(args: { response: ResponseId }): Promise<void>

  // ---- Cookies : un bocal par collection, et un (`null`) pour les requêtes sans collection

  cookiesList(args: { collection: CollectionId | null }): Promise<Array<Cookie>>
  cookieReveal(args: { collection: CollectionId | null; key: CookieKey }): Promise<string>
  /** `replaces` : ancienne clé, si l'utilisateur a changé le nom, le domaine ou le chemin. */
  cookieSave(args: { collection: CollectionId | null; cookie: Cookie; replaces: CookieKey | null }): Promise<void>
  cookiesDelete(args: { collection: CollectionId | null; keys: Array<CookieKey> }): Promise<void>

  // ---- Imports

  /**
   * Ouvre toujours un nouveau document : la requête affichée n'est jamais remplacée. Rejette avec `ui.curl.no_address` ou
   * `ui.curl.too_large`.
   */
  curlOpen(args: { text: string; collection: CollectionId | null }): Promise<CurlImport>
  /**
   * Dialogue du système, puis aperçu, noms et conflits de la destination compris. N'écrit rien. `collection` :
   * `null` pour en créer une ; un environnement Postman y sera alors seul.
   */
  importPick(args: { collection: CollectionId | null; parent: RelPath }): Promise<ImportPlan | null>
  /**
   * Refait le plan du même fichier pour un autre nom ou une autre destination, sans redemander le fichier ni rien écrire.
   * L'ancien plan ne s'applique plus : ce qui sera créé est toujours ce que montre l'écran.
   */
  importPlace(args: { plan: ImportId; collection: CollectionId | null; parent: RelPath; name: string }): Promise<ImportPlan>
  /**
   * Demande où créer le dossier s'il faut une collection. Si le plan a des secrets et que le coffre ne peut pas les
   * recevoir, rejette avant d'écrire le premier fichier ; le plan reste valable. `ui.import.name_kept` : ouvert depuis le plan, il
   * garde les secrets d'un élément absent de ce nom.
   */
  importApply(args: { plan: ImportId }): Promise<ImportResult | null>
  /**
   * Met à la corbeille ce que l'import a créé, sauf ce qui a été modifié depuis, et efface ses secrets du coffre.
   * Possible jusqu'à l'import suivant ou à la fermeture de l'application. Rend ce qui reste : éléments modifiés ou renommés
   * depuis, ici ou hors de l'application, brouillon compris, et dans une collection créée par l'import, ceux qui y ont été ajoutés ;
   * `opencollection.yml` si une requête jamais enregistrée y est encore ouverte. S'il n'y reste rien, elle se ferme. Aucun
   * `docChanged` pour ce qui part : l'interface ferme les onglets dont le fichier a quitté l'arbre.
   */
  importUndo(args: { plan: ImportId }): Promise<Array<RelPath>>
}

// ---- Contenu d'un document : ce que l'interface lit et écrit dans `Content.value`
//
// Format OpenCollection, tel que le lit `core/src/model`. Tout champ est facultatif, et tout champ
// inconnu se garde : modifier une copie de l'objet reçu, ne jamais le reconstruire.

/** Bruno écrit aussi des nombres et des booléens sans guillemets. */
export type FileText = string | number | boolean

interface Open {
  [other: string]: unknown
}

export interface RequestFile extends Open {
  info?: { name?: FileText; type?: string; tags?: Array<FileText> } & Open
  http?: {
    method?: FileText
    url?: FileText
    headers?: Array<Entry>
    /** Les lignes `query` reflètent l'URL, qui seule part ; les lignes `path` portent la valeur des `:nom`. */
    params?: Array<Param>
    body?: Body | Array<BodyVariant>
    auth?: Auth
  } & Open
  runtime?: { variables?: Array<FileVariable> } & Open
  settings?: RequestSettings
}

/** `folder.yml` et `opencollection.yml` : ce que leurs requêtes héritent. */
export interface ParentFile extends Open {
  /** `tags` : pour un dossier, elles valent pour ce qu'il contient. */
  info?: { name?: FileText; tags?: Array<FileText> } & Open
  request?: {
    headers?: Array<Entry>
    auth?: Auth
    variables?: Array<FileVariable>
    settings?: { http?: RequestSettings } & Open
  } & Open
  /** Dans `opencollection.yml` seulement. */
  config?: { proxy?: ProxyOfCollection; clientCertificates?: Array<ClientCertificate> } & Open
}

/** Certificat présenté aux serveurs de ce nom. Chemins depuis la collection, ou entiers. */
export interface ClientCertificate extends Open {
  /** `*` admis, et un port. */
  domain?: FileText
  /** Absent : `pkcs12` si son fichier est écrit, sinon `pem`. */
  type?: 'pem' | 'pkcs12'
  certificateFilePath?: FileText
  /** Vide : la clé est dans le même fichier. */
  privateKeyFilePath?: FileText
  pkcs12FilePath?: FileText
  passphrase?: FileText
  disabled?: boolean
}

/** `inherit` absent ou vrai : celui de l'application. `disabled` l'emporte : aucun. */
export interface ProxyOfCollection extends Open {
  inherit?: boolean
  disabled?: boolean
  config?: {
    /** Absent : `http`. */
    protocol?: FileText
    hostname?: FileText
    /** Absent : celui du protocole. */
    port?: FileText
    /** La méthode s'écrit devant le nom : `digest:ada`, `ntlm:DOMAINE\\ada`, `negotiate:`. */
    auth?: { username?: FileText; password?: FileText; disabled?: boolean } & Open
    /** Séparées par une virgule. */
    bypassProxy?: FileText
  } & Open
}

export interface EnvironmentFile extends Open {
  name?: FileText
  color?: string
  /** Parents, par le nom de leur fichier. Le dernier l'emporte. */
  extends?: FileText | Array<FileText>
  variables?: Array<FileVariable>
  clientCertificates?: Array<ClientCertificate>
}

export interface Entry extends Open {
  name?: FileText
  value?: FileText
  disabled?: boolean
}

export interface Param extends Entry {
  type?: 'query' | 'path'
}

/** La valeur d'une variable secrète est dans le coffre. Écrite à la main dans le fichier, elle arrive masquée. */
export interface FileVariable extends Open {
  name?: FileText
  secret?: boolean
  value?: FileText | { type: string; data: FileText } | Array<Open>
  disabled?: boolean
}

/** `keepAliveInterval`, que le format prévoit aussi, ne sert à aucune requête HTTP. */
export interface RequestSettings extends Open {
  encodeUrl?: boolean | 'inherit'
  /** En millisecondes ; 0 : sans limite. */
  timeout?: number | 'inherit'
  followRedirects?: boolean | 'inherit'
  maxRedirects?: number | 'inherit'
  forwardAuthorizationHeader?: boolean | 'inherit'
  /** En-têtes automatiques à ne pas envoyer. Sans effet sur `Host`, ni sur un en-tête écrit. */
  omitHeaders?: Array<FileText>
}

/** Le fichier peut porter un type absent d'ici : garder un cas par défaut, en lecture seule. */
export type Body =
  | ({ type: 'json' | 'xml' | 'text'; data?: FileText } & Open)
  | ({ type: 'form-urlencoded'; data?: Array<Entry> } & Open)
  | ({ type: 'multipart-form'; data?: Array<MultipartField> } & Open)
  | ({ type: 'file'; data?: Array<FileEntry> } & Open)
  | ({ type: 'none' } & Open)

/** Seule la variante choisie s'édite ; les autres se gardent (F-REQ-12). */
export interface BodyVariant extends Open {
  title?: FileText
  selected?: boolean
  body?: Body
}

export interface MultipartField extends Open {
  name?: FileText
  type?: 'text' | 'file'
  /** Texte, ou liste de chemins si `type` vaut `file`. */
  value?: FileText | Array<FileText>
  /** Vide : aucun pour un texte, d'après l'extension pour un fichier. */
  contentType?: FileText
  disabled?: boolean
}

export interface FileEntry extends Open {
  filePath?: FileText
  /** Vide : `application/octet-stream`. */
  contentType?: FileText
  /** Un seul part ; aucun s'il n'y en a pas de choisi. */
  selected?: boolean
}

/**
 * Absente ou `none` : aucune authentification, et l'héritage s'arrête là. Une nouvelle requête écrit donc `inherit`.
 * Même remarque que pour `Body` sur les types absents d'ici. Mot de passe, jeton, valeur de clé et secret
 * client ne contiennent que des `{{…}}`.
 */
export type Auth =
  | 'inherit'
  | 'none'
  | ({ type: 'basic'; username?: FileText; password?: FileText } & Open)
  | ({ type: 'bearer'; token?: FileText } & Open)
  | ({ type: 'digest'; username?: FileText; password?: FileText } & Open)
  /** Negotiate (Kerberos) s'écrit ainsi, avec le domaine `negotiate:`. Sans nom ni mot de passe : la session ouverte. */
  | ({ type: 'ntlm'; username?: FileText; password?: FileText; domain?: FileText } & Open)
  | ({ type: 'apikey'; key?: FileText; value?: FileText; placement?: 'header' | 'query' } & Open)
  | ({ type: 'wsse'; username?: FileText; password?: FileText } & Open)
  | ({ type: 'awsv4'; accessKeyId?: FileText; secretAccessKey?: FileText; sessionToken?: FileText; service?: FileText; region?: FileText; profileName?: FileText } & Open)
  | OAuth1
  | ({ type: 'akamai-edgegrid'; accessToken?: FileText; clientToken?: FileText; clientSecret?: FileText; baseURL?: FileText; headersToSign?: FileText; nonce?: FileText; timestamp?: FileText } & Open)
  | OAuth2

export interface OAuth1 extends Open {
  type: 'oauth1'
  consumerKey?: FileText
  consumerSecret?: FileText
  accessToken?: FileText
  accessTokenSecret?: FileText
  callbackUrl?: FileText
  verifier?: FileText
  signatureMethod?: 'HMAC-SHA1' | 'HMAC-SHA256' | 'HMAC-SHA512' | 'RSA-SHA1' | 'RSA-SHA256' | 'RSA-SHA512' | 'PLAINTEXT'
  /** Pour RSA seulement : un chemin ou un texte PEM, selon `type`. */
  privateKey?: { type?: 'file' | 'text'; value: FileText } & Open
  timestamp?: FileText
  nonce?: FileText
  version?: FileText
  realm?: FileText
  placement?: 'header' | 'query' | 'body'
  includeBodyHash?: boolean
}

export interface OAuth2 extends Open {
  type: 'oauth2'
  flow?: 'client_credentials' | 'resource_owner_password_credentials' | 'authorization_code' | 'implicit'
  /** Rust n'ouvre dans le navigateur qu'une adresse `http` ou `https`. */
  authorizationUrl?: FileText
  accessTokenUrl?: FileText
  /** Vide : celle du jeton. */
  refreshTokenUrl?: FileText
  /** Rust n'accepte que `http` vers cette machine. Vide : `http://127.0.0.1/callback`, sur un port libre. */
  callbackUrl?: FileText
  credentials?: {
    clientId?: FileText
    clientSecret?: FileText
    /** Absent : dans le corps. */
    placement?: 'basic_auth_header' | 'body'
  } & Open
  resourceOwner?: { username?: FileText; password?: FileText } & Open
  scope?: FileText
  /** Rust y ajoute toujours une part aléatoire. */
  state?: FileText
  pkce?: { method?: 'S256' | 'plain'; disabled?: boolean } & Open
  /** `header` : mot placé devant le jeton dans `Authorization`. `query` : paramètre d'adresse. `header` l'emporte. */
  tokenConfig?: { placement?: { header?: FileText; query?: FileText } & Open; source?: 'access_token' | 'id_token' } & Open
  additionalParameters?: { authorizationRequest?: Array<AddedParameter>; accessTokenRequest?: Array<AddedParameter>; refreshTokenRequest?: Array<AddedParameter> } & Open
  /** Absents : demandé à l'envoi, jamais renouvelé. */
  settings?: { autoFetchToken?: boolean; autoRefreshToken?: boolean } & Open
}

/** `placement` absent : un en-tête, que Rust refuse pour l'autorisation. */
export interface AddedParameter extends Open {
  name?: FileText
  value?: FileText
  placement?: 'header' | 'query' | 'body'
}
