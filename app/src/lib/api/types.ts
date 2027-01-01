// Types échangés avec le cœur, tels que Rust devra les sérialiser (`app/src-tauri/src/api.rs`, à écrire).
// Un test Rust comparera chaque déclaration : voir docs/06-interface.md, section 8.
// `null` : absent. Durées et dates en millisecondes, dates depuis 1970, tailles en octets.

// ---- Identifiants et erreurs

/** Dossier de collection ouvert. Ce n'est pas l'UUID de `iamapi.json` : deux copies le partagent. */
export type CollectionId = string

/** Document ouvert : requête, dossier, collection ou environnement. Survit au renommage et au redémarrage. */
export type DocId = string

/** Choisi par la webview (`crypto.randomUUID()`), pour reconnaître les événements avant la fin de l'appel. */
export type SendId = string

/** Rust garde les réponses des 20 derniers envois de la session, tous documents confondus. */
export type ResponseId = string

/** Réponse découpée en rangées, pour un format et un masquage donnés. */
export type ViewId = string

export type ImportId = string

/** Chemin dans la collection, séparé par `/`, sans `..` ni racine. Vide : la collection elle-même. */
export type RelPath = string

/** Rejet de toute commande. Le texte est dans `locales/`, à la clé `code`. Aucun paramètre ne porte de secret. */
export type Failure = {
  code: string
  params: { [key in string]: string }
  /** Pointeur JSON du champ fautif dans le document : `/http/headers/0/name`. */
  field: string | null
}

// ---- Démarrage, réglages, session

export type Startup = {
  version: string
  /** Langue du système, employée quand `settings.language` vaut `system`. */
  language: Language
  settings: Settings
  session: Session
  /** À l'état `loading`, seuls `id`, `root` et `name` (nom du dossier) sont sûrs. */
  collections: Array<Collection>
  /** Ce qui n'a pas pu être relu (réglages, session…) sans empêcher le démarrage. */
  failures: Array<Failure>
}

export type Language = 'fr' | 'en'

export type Settings = {
  language: LanguageChoice
  theme: Theme
  /** En pour cent, de 80 à 200. */
  zoom: number
  /** Un simple clic dans l'arbre ouvre un onglet que le clic suivant remplace. */
  temporaryTabs: boolean
  globalVariables: string
  /** 0 : sans limite. */
  timeoutMs: number
  followRedirects: boolean
  maxRedirects: number
  verifyTls: boolean
  proxy: ProxySettings
  /** Autorité ajoutée à celles du système, ou à leur place. */
  certificateAuthority: CertificateAuthority | null
  clientCertificates: Array<CertificateSetting>
}

export type LanguageChoice = 'system' | 'fr' | 'en'

export type Theme = 'dark' | 'light' | 'system'

export type CertificateAuthority = {
  path: string
  replacesSystem: boolean
}

export type CertificateKind = 'pem' | 'pkcs12'

export type CertificateSetting = {
  id: string
  /** `hôte`, ou un motif avec `*`, suivi au besoin de `:port`. */
  domain: string
  kind: CertificateKind
  /** Le certificat en PEM, ou le fichier PKCS #12. */
  certificatePath: string
  /** Clé en PEM. Vide : elle est dans le même fichier. */
  keyPath: string
  /** Lecture seule : la phrase de passe est au coffre. */
  hasPassphrase: boolean
  /** Saisie, pour `settingsSave` seulement, et jamais rendue. `null` : inchangée ; vide : oubliée. */
  passphrase: string | null
  disabled: boolean
}

export type ProxySettings = {
  mode: ProxyMode
  protocol: ProxyProtocol
  host: string
  /** `null` : port habituel du protocole. */
  port: number | null
  username: string
  /** Lecture seule : le mot de passe est dans le coffre et se change par `settingsSave`. */
  hasPassword: boolean
  method: ProxyAuth
  bypass: Array<string>
  /** Mode `script` : adresse `http`, `https` ou `file:` du script qui choisit le proxy (PAC), ou chemin d'un fichier. */
  script: string
}

export type ProxyMode = 'system' | 'off' | 'manual' | 'script'

export type ProxyProtocol = 'http' | 'https' | 'socks4' | 'socks5'

/** Sans effet en SOCKS. NTLM et Negotiate sans nom : la session ouverte sur ce poste. */
export type ProxyAuth = 'basic' | 'digest' | 'ntlm' | 'negotiate'

/** Retrouvée au redémarrage. Aucun texte saisi : les brouillons sont gardés à part. */
export type Session = {
  tabs: Array<Tab>
  active: DocId | null
  expanded: { [key in CollectionId]: Array<RelPath> }
  /** `null` : jamais réglée, l'interface la choisit d'après la fenêtre. */
  treeWidth: number | null
  responsePosition: ResponsePosition
  /** Part de la requête, en pour cent : réponse à droite, puis réponse en bas. */
  requestShare: [number, number]
  responseFormat: ResponseFormat
}

/**
 * Nom et méthode sont répétés ici pour peindre les onglets avant de lire le moindre fichier ; collection et chemin, pour
 * fermer ceux d'une collection ou d'un élément mis à la corbeille.
 */
export type Tab = {
  doc: DocId
  /** Mêmes valeurs que dans `Doc`. */
  collection: CollectionId | null
  path: RelPath | null
  name: string
  method: string
  temporary: boolean
}

export type ResponsePosition = 'right' | 'bottom'

// ---- Collections et arbre

/** Ce que l'utilisateur a permis aux scripts d'une collection, jusqu'à la fermeture de l'application. `modules` : lire aussi ses fichiers. */
export type ScriptAccess = 'off' | 'on' | 'modules'

/**
 * Serveur accepté. `scope` : portée du secret `name`, telle que `environment/Recette`, ou accord de la collection entière :
 * `scripts`, `proxy` et `session`, sans nom ; `profile`, et le nom du profil AWS ; `unchecked`, et la requête dont le certificat
 * n'est pas contrôlé. `server` : masqué s'il est tiré d'un secret.
 */
export type AllowedServer = { scope: string; name: string; server: string }

export type Collection = {
  scripts: ScriptAccess
  id: CollectionId
  name: string
  /** Dossier choisi par l'utilisateur. À afficher : aucune commande ne l'accepte. */
  root: string
  /** Fichiers hors du dossier que ses requêtes peuvent joindre, à afficher. `filesForget` en retire un par son rang. */
  allowedFiles: Array<string>
  /** Certificats et clés de signature d'ailleurs, à afficher. `filesForget` les retire avec `certificate`. */
  allowedCertificates: Array<string>
  state: CollectionState
  environments: Array<Environment>
  /** Environnement actif. */
  environment: RelPath | null
}

export type CollectionState =
  | { type: 'loading' }
  | { type: 'ready' }
  /** Le reste de l'application continue ; `collectionRetry` réessaie. */
  | { type: 'unreachable'; failure: Failure }
  /** Même UUID qu'un dossier déjà connu. Tout marche sauf les secrets, jusqu'à `collectionIdentify`. */
  | {
      type: 'copied'
      original: string
      /** Vrai : l'original est toujours là, « je l'ai déplacée » n'est pas proposé. */
      verified: boolean
      /** Dossiers qui n'ont pas pu être relus, le plus probable d'abord. */
      candidates: Array<string>
    }
  /** Prête, sous une identité neuve : ce dossier a des secrets sous l'ancienne. Tout marche sans eux ; `collectionReclaim`. */
  | { type: 'renewed'; secrets: Array<SecretPlace> }

/** Un secret et sa place dans le coffre. Jamais sa valeur. */
export type SecretPlace = {
  name: string
  /** « Portée d'un secret », docs/06 section 3 : `collection`, `environment/Recette`… */
  scope: string
}

export type CopyAnswer =
  /** Les deux dossiers partagent leurs secrets. */
  | { type: 'share' }
  /** C'est une copie : nouvel UUID, aucun secret. */
  | { type: 'copy' }
  /** Déplacée. `from` : rang dans `candidates`. */
  | { type: 'moved'; from: number }

export type Environment = {
  path: RelPath
  name: string
  /** `#RRGGBB`, contrôlé par Rust : c'est une donnée du fichier, posée dans une couleur CSS. */
  color: string | null
  /** Serveur visé, à montrer dans le menu : valeur de `host`, sinon de `baseUrl`, si elle n'est ni secrète ni vide. */
  address: string | null
  /** Demander confirmation avant d'écrire. Gardé sur ce poste, pas dans la collection. */
  protected: boolean
  failure: Failure | null
}

/** Ligne de l'arbre. La liste est à plat, dans l'ordre d'affichage ; `depth` donne la hiérarchie. */
export type TreeNode = {
  path: RelPath
  /** À partir de 1 : un élément à la racine de la collection. */
  depth: number
  name: string
  kind: NodeKind
  /** Vide si ce type de requête n'en a pas. */
  method: string
  /** Adresse telle qu'écrite dans le fichier, `{{…}}` compris, valeurs sensibles masquées. Vide pour un dossier. */
  address: string
  /** Fichier illisible : il reste visible. */
  failure: Failure | null
}

export type NodeKind = 'folder' | 'http' | 'graphql' | 'grpc' | 'websocket' | 'script' | 'app' | 'unknown'

export type NewItem = 'request' | 'folder' | 'environment'

// ---- Documents et brouillons

export type Doc = {
  id: DocId
  /** `null` : requête « Sans titre » ouverte hors de toute collection. */
  collection: CollectionId | null
  /** `null` tant que le document n'a jamais été enregistré. */
  path: RelPath | null
  kind: DocKind
  name: string
  content: Content
  /** Dernière révision reçue par Rust. La suivante doit être plus grande. */
  revision: number
  /** Version du fichier dont part `content`, à rendre telle quelle à `docDraft`. `null` : aucun fichier. */
  base: string | null
  state: DocState
  /** Ce que le cœur n'a pas su lire, chaque problème avec son `field`. */
  issues: Array<Failure>
}

/** État d'un document après réception de son brouillon. */
export type Draft = {
  state: DocState
  issues: Array<Failure>
}

export type DocKind = 'request' | 'folder' | 'collection' | 'environment'

export type Content =
  /**
   * L'objet du fichier, champs inconnus compris, à lire avec les types de `index.ts`. Une valeur sensible
   * écrite en clair dans le fichier y est remplacée par `{{$masked:<pointeur JSON>}}`.
   */
  | { type: 'value'; value: Record<string, unknown> }
  /** Fichier que l'analyseur refuse. Son texte ne vient que sur demande, par `docAsText`. */
  | { type: 'unreadable'; failure: Failure }
  /** Texte demandé par l'utilisateur. Rien n'y est masqué. */
  | { type: 'text'; text: string }

/**
 * - `saved` : identique au fichier ; pour une requête jamais enregistrée, vide comme `docNew` l'a rendue ;
 * - `conflict` : brouillon, et le fichier a changé depuis ;
 * - `deleted` : le fichier a disparu, ce qui était à l'écran devient un brouillon.
 */
export type DocState = 'saved' | 'draft' | 'conflict' | 'deleted'

export type Comparison = {
  mine: Side
  disk: Side
}

export type Side =
  /** Texte YAML complet, valeurs sensibles masquées sauf si `reveal` l'a demandé. */
  | { type: 'text'; text: string }
  /** Le fichier a disparu. */
  | { type: 'gone' }
  /** Impossible à masquer, donc à montrer sans `reveal`. */
  | { type: 'unreadable'; failure: Failure }

// ---- Variables et secrets

export type Variable = {
  name: string
  /** Valeur résolue, passages secrets masqués. `null` si la variable est secrète. */
  value: string | null
  /** Telle qu'écrite, ses `{{…}}` compris : c'est elle qui se modifie. `null` si la variable est secrète. */
  written: string | null
  secret: boolean
  /** Déclarée secrète, sans valeur sur ce poste. */
  missing: boolean
  origin: Origin
  /** Niveaux plus faibles qui définissent le même nom. */
  shadows: Array<Origin>
}

export type Origin = {
  level: Level
  /** Nom du dossier ou de l'environnement ; vide sinon. */
  name: string
  /** Document qui la déclare. `null` : le document affiché lui-même, les réglages globaux ou un script. */
  path: RelPath | null
}

/** `session` : écrite par un script, en mémoire seulement. */
export type Level = 'session' | 'request' | 'folder' | 'environment' | 'collection' | 'global'

/**
 * Où écrire une variable, vu du document affiché : `null` pour lui-même, sinon le chemin d'un de ses dossiers, de
 * l'environnement actif, d'un de ses parents (`extends`) ou de la collection (vide). Rust refuse tout autre chemin.
 */
export type VariableTarget = RelPath | null

export type Vault =
  /** Le trousseau du système répond, parfois après une question à l'utilisateur. */
  | { type: 'opening' }
  | { type: 'ready' }
  /** Protégé par une phrase de passe, à donner à `vaultUnlock`. */
  | { type: 'locked' }
  /** `canCreate` : `vaultUnlock` peut créer un coffre protégé par une phrase de passe. */
  | { type: 'unavailable'; failure: Failure; canCreate: boolean }

// ---- Aperçu et envoi

/** Ce qui partirait maintenant, secrets masqués. */
export type Preview = {
  method: string
  address: string
  headers: Array<Header>
  bodySize: number
  /**
   * Défaut de syntaxe du corps JSON ou XML, une fois les variables remplacées : `convert.syntax`. Ligne et colonne
   * désignent le texte écrit, juste après le dernier élément valide ; `expected` dit ce qui manque.
   */
  bodyFailure: Failure | null
  auth: AppliedAuth | null
  /** Proxy qui recevrait la requête. */
  proxy: ProxyUse | null
  /** Un script désigné par les réglages, ceux d'IamApi ou de Windows, choisira le proxy à l'envoi : `proxy` vaut alors `null`. */
  proxyByScript: boolean
  missing: Array<Missing>
  /**
   * Ce que l'envoi écrirait, dans l'ordre : demandes de jeton, s'il en faut un, puis la requête si elle n'est ni GET, ni HEAD, ni
   * OPTIONS. À confirmer dans un environnement protégé.
   */
  writes: Array<Write>
  /** Faux : le certificat du serveur de cette adresse n'est pas contrôlé pour cette requête, sur ce poste (`docVerifyTls`). */
  verifyTls: boolean
  /** Présent dans la requête ou hérité, mais pas encore pris en charge : à signaler avant l'envoi. */
  ignored: Array<Ignored>
}

export type Header = {
  name: string
  /** `•••` à la place de chaque passage sensible. */
  value: string
  masked: boolean
  /** Niveau qui l'écrit. `null` : ajouté par l'application, ou reçu du serveur. */
  origin: Origin | null
}

export type AppliedAuth = {
  /** Type écrit dans le fichier : `basic`, `bearer`, `apikey` ou `oauth2`. */
  kind: string
  origin: Origin
}

export type ProxyUse = {
  /**
   * `hôte:port`. L'hôte est celui qui sera joint : en minuscules et en punycode, donc en ASCII. Autre chose y veut dire qu'il
   * porte un secret (`•••`) ou attend une valeur (`{{…}}`) : il ne se propose pas à l'accord.
   */
  address: string
  /** Écrit par la collection, donc peut-être par quelqu'un d'autre : à montrer près de l'adresse réelle. */
  fromCollection: boolean
  /** L'utilisateur a accepté cet hôte et ce port (`proxyAllow`). Toujours vrai s'il ne vient pas de la collection. */
  allowed: boolean
}

export type Missing = {
  name: string
  secret: boolean
  /** Où elle est déclarée sans valeur : sa valeur se saisit là, pas ailleurs. `null` : déclarée nulle part. */
  origin: Origin | null
  /** Noms des environnements de la collection où elle a une valeur. */
  elsewhere: Array<string>
  /** Endroits de la requête qui l'emploient, hérités compris. Vide : seul le proxy de la collection l'emploie. */
  usedIn: Array<Place>
}

export type Place = 'address' | 'headers' | 'auth' | 'body'

export type Ignored = 'scripts' | 'assertions' | 'actions' | 'externalSecrets'

/** Réglages d'envoi d'un document qui n'en dirait rien, chacun avec le niveau qui le fixe. */
export type InheritedSettings = {
  /** En millisecondes ; 0 : sans limite. */
  timeout: InheritedNumber
  followRedirects: InheritedSwitch
  maxRedirects: InheritedNumber
  encodeUrl: InheritedSwitch
  forwardAuthorizationHeader: InheritedSwitch
  /** `omitHeaders` de tous les niveaux au-dessus, réunis : aucun plus proche ne remet un en-tête retiré plus haut. */
  omitHeaders: Array<OmittedHeader>
}

/** `origin` : `null` pour une valeur de l'application. */
export type InheritedNumber = { value: number; origin: Origin | null }

export type InheritedSwitch = { value: boolean; origin: Origin | null }

export type OmittedHeader = { name: string; origin: Origin }

/** Jeton OAuth 2.0 de cette configuration, pour l'environnement actif. Sa valeur ne sort jamais de Rust. */
export type Token = {
  state: TokenState
  /** `null` : le serveur ne l'a pas dit. */
  expiresAt: number | null
  /** Ce que `tokenFetch` écrirait. Vide : seul le navigateur est contacté, ou l'adresse n'est pas la bonne. */
  writes: Array<Write>
}

export type TokenState = 'none' | 'valid' | 'expired'

/** Requête qui change peut-être quelque chose sur un serveur. Adresse réelle, masquée. */
export type Write = { method: string; address: string }

/** `authorize` : le navigateur du système attend l'accord de l'utilisateur. `token` : la demande de jeton elle-même. */
export type Phase = 'authorize' | 'token' | 'dns' | 'connect' | 'proxy' | 'tls' | 'send' | 'wait' | 'download'

export type Check = { name: string; failure: string | null }

/** Fonction de `console`, ou tableau de `bru.visualize`. */
export type ConsoleLevel = 'log' | 'info' | 'debug' | 'warn' | 'error' | 'table'

export type ConsoleLine = { level: ConsoleLevel; text: string }

export type Exchange = {
  checks: Array<Check>
  journal: Array<ConsoleLine>
  /** Ses scripts ont préparé une page : `responseOpenPage`. */
  page: boolean
  response: ResponseId
  /** Celui de l'envoi, même si l'environnement actif a changé depuis. */
  environment: Environment | null
  sentAt: number
  /** De la dernière étape, comme `sent` : un 303 change POST en GET. */
  method: string
  address: string
  /** En-têtes envoyés à la dernière étape, masqués comme les autres. */
  sent: Array<Header>
  version: string
  status: number
  /** Vide en HTTP/2. */
  reason: string
  headers: Array<Header>
  /** Nombre de lignes d'en-tête illisibles, écartées. */
  discarded: number
  timings: Timings
  /** Adresse jointe : celle du proxy, s'il y en a un. */
  remote: string
  proxy: string | null
  /** Ce qui l'a choisi, ou de s'en passer. `null` : rien n'en désigne pour cette adresse. */
  proxySource: ProxySource | null
  /** Pourquoi le script qui choisit le proxy n'a pas servi : la requête est partie sans lui. */
  scriptSkipped: Failure | null
  /** Le proxy saisi à la main n'a pas servi : l'adresse est sur ce poste. */
  proxySetAside: boolean
  tls: Tls | null
  /** Ce qui a répondu au défi du serveur, et à celui du proxy. */
  login: LoginUsed | null
  proxyLogin: LoginUsed | null
  /** Certificat client que le serveur a reçu. */
  clientCertificate: SentCertificate | null
  /** Le serveur a refusé sans avoir demandé le certificat prévu pour lui : il n'est pas parti. */
  certificateUnasked: Failure | null
  redirects: Array<Redirect>
  /** Reçu, avant décompression. */
  wireSize: number
  size: number
  contentType: string | null
  body: BodyKind
  /** Le serveur a coupé sans l'annoncer : le corps est peut-être incomplet. */
  endUnconfirmed: boolean
}

/** `chosen` : écrit par la collection ou saisi à la main. `detected` : script que le réseau annonce (WPAD). */
export type ProxySource = 'chosen' | 'environment' | 'system' | 'script' | 'detected'

/** Dernière étape seulement, sauf `total`, redirections comprises. `null` : cette phase n'a pas eu lieu. */
export type Timings = {
  dns: number | null
  connect: number
  proxy: number | null
  tls: number | null
  send: number
  wait: number
  download: number
  total: number
}

export type Tls = {
  version: string
  cipher: string | null
  /** Défaut du certificat, passé outre parce que la vérification est coupée. */
  ignored: Failure | null
}

export type Redirect = {
  status: number
  /** Celle qui a répondu par ce statut. La dernière étape est dans `Exchange.address`. */
  address: string
  /** En-têtes retirés parce que l'origine change. */
  removed: Array<string>
}

/** `protocol` : `Digest`, `NTLM` ou `Kerberos`. `isFallback` : NTLM faute de ticket Kerberos. */
export type LoginUsed = {
  protocol: string
  isFallback: boolean
}

export type SentCertificate = {
  subject: string
  /** SHA-256. */
  fingerprint: string
}

export type BodyKind = 'empty' | 'json' | 'xml' | 'html' | 'text' | 'image' | 'binary'

// ---- Corps de la réponse

export type ResponseFormat = 'pretty' | 'raw'

export type ResponseView = {
  id: ViewId
  /** `raw` si la mise en forme a été refusée ; `failure` dit alors pourquoi. */
  format: ResponseFormat
  failure: Failure | null
  rows: number
  /** Sous les seuils : charger toutes les rangées et employer l'éditeur complet. */
  whole: boolean
  /** Au moins un passage est masqué. */
  masked: boolean
}

export type Row = {
  text: string
  /** Numéro de ligne, à partir de 1. 0 : suite de la rangée précédente. */
  line: number
  fold: Fold | null
}

/** Position dans une vue : rangée à partir de 0, puis unités UTF-16. */
export type RowPlace = { row: number; start: number }

export type Fold =
  | { type: 'open' }
  /** `lines` : nombre de lignes cachées. */
  | { type: 'closed'; lines: number }

export type Match = {
  /** Rang du résultat, de 0 à `total - 1`. */
  index: number
  total: number
  /** Le compte s'est arrêté au plafond. */
  capped: boolean
  row: number
  /** En unités UTF-16, comme les chaînes JavaScript. */
  start: number
  length: number
  /** Nouveau nombre de rangées de la vue : le passage a pu être déplié. */
  rows: number
}

// ---- Cookies

export type CookieKey = {
  /** Un point devant : le cookie vaut aussi pour les sous-domaines. Sans lui, deux cookies distincts auraient la même clé. */
  domain: string
  path: string
  name: string
}

export type Cookie = {
  key: CookieKey
  /** Toujours `null` en lecture. En écriture, `null` : inchangée. */
  value: string | null
  /** `null` : jusqu'à la fermeture de l'application. */
  expiresAt: number | null
  /** Envoyé à ce seul hôte, pas à ses sous-domaines. */
  hostOnly: boolean
  secure: boolean
  httpOnly: boolean
  sameSite: SameSite | null
}

export type SameSite = 'strict' | 'lax' | 'none'

// ---- Imports

export type ImportPlan = {
  /** Désigne aussi la destination et le nom : `importPlace` en donne un autre. */
  id: ImportId
  kind: ImportKind
  /** De la collection ou de l'environnement créé ; du dossier, dans une collection qui existe. */
  name: string
  /** Requêtes comptées dans la source : autant que de lignes du rapport où `request` est vrai. */
  requests: number
  /** Valeurs secrètes trouvées en clair, et où elles iront dans le coffre. */
  secrets: Array<SecretPlace>
  lines: Array<ImportLine>
}

export type ImportKind = 'postmanCollection' | 'postmanEnvironment'

export type ImportLine = {
  /** Emplacement dans la source, pour l'affichage : noms séparés par ` / `, écrits par n'importe qui. */
  source: string
  request: boolean
  status: ImportStatus
  /** Fichier créé. Rien n'est jamais remplacé : un nom déjà pris en donne un autre. */
  target: RelPath | null
  /** Le nom a été changé pour cette raison. */
  renamed: boolean
  reasons: Array<Failure>
}

export type ImportStatus = 'converted' | 'degraded' | 'ignored'

export type ImportResult = {
  collection: CollectionId
  lines: Array<ImportLine>
}

export type CurlImport = {
  doc: Doc
  lines: Array<ImportLine>
}

// ---- Exécution en série

/** Ce qu'un dossier ou une collection donne à jouer. */
export type SeriesContent = {
  items: Array<SeriesItem>
  /** Ce qu'il contient aussi, et qui ne s'envoie pas : pages, scripts seuls. */
  aside: Array<RelPath>
}

/** Une requête du dossier ou de la collection, dans l'ordre de l'arbre. */
export type SeriesItem = {
  path: RelPath
  name: string
  /** Vide si le fichier est illisible : `failure` dit pourquoi. */
  method: string
  /** Les siennes, puis celles de ses dossiers, sans doublon. */
  tags: Array<string>
  /** Elle a des tests ou des vérifications actives. */
  tested: boolean
  /** Elle, un de ses dossiers ou la collection a de quoi ne jouer qu'avec l'accord des scripts : scripts, vérifications, extractions. */
  scripted: boolean
  /** Elle reste dans la série, et y échoue. */
  failure: Failure | null
}

/** Fichier de données choisi. Une ligne : une itération. */
export type SeriesData = {
  /** Nom du fichier, sans son dossier. */
  name: string
  rows: number
  columns: Array<string>
  /** Ses cinq premières lignes. */
  sample: Array<Array<string>>
}

/** Ce qu'il faut jouer, et comment. */
export type SeriesOrder = {
  /** Dans cet ordre. */
  items: Array<RelPath>
  /** Sans effet avec `data`. */
  iterations: number
  /** Une itération par ligne du fichier choisi par `seriesDataPick`. */
  data: boolean
  /** Entre deux requêtes d'une même file, d'une itération à l'autre comprise, en millisecondes. */
  delay: number
  /** Itérations de front. */
  lanes: number
  /** S'arrêter au premier échec. */
  bail: boolean
  /** Un statut de 400 ou plus est un échec. */
  failOnStatus: boolean
  /** Comme pour `requestSend` : ce que montre l'écran. */
  scripts: boolean
}

/** `skipped` : par un de ses scripts. `notRun` : la série s'est arrêtée avant. */
export type SeriesOutcome = 'passed' | 'failed' | 'skipped' | 'notRun'

export type SeriesEntry = {
  /** Désigne sa réponse, pour `seriesExchange`. */
  rank: number
  /** À partir de 0. */
  iteration: number
  path: RelPath
  name: string
  outcome: SeriesOutcome
  method: string
  /** Telle qu'envoyée, masquée. Vide si rien n'est parti. */
  address: string
  status: number | null
  duration: number
  size: number
  checks: Array<Check>
  journal: Array<ConsoleLine>
  /** Pourquoi elle a échoué, si ce n'est pas un test. */
  error: string | null
  /** Sa réponse peut se relire. */
  kept: boolean
}

export type SeriesStop =
  /** Premier échec, avec `bail`. */
  | { type: 'bail' }
  | { type: 'script' }
  | { type: 'cancelled' }
  /** Un accord a manqué, ou une étape demandée par un script n'existe pas. */
  | { type: 'refused'; failure: Failure }

export type SeriesSummary = {
  passed: number
  failed: number
  skipped: number
  notRun: number
  /** Réponses de statut 400 ou plus qu'aucun test n'a regardées : elles ne font rien échouer. */
  unchecked: number
  duration: number
  success: boolean
  /** `null` : jouée jusqu'au bout. */
  stop: SeriesStop | null
}

export type ReportFormat = 'html' | 'json' | 'junit'

// ---- Événements

/** Tout ce que Rust annonce de lui-même, dans l'ordre, par un seul canal. */
export type AppEvent =
  /** Chargée, injoignable, copiée, ou environnements modifiés. */
  | { type: 'collectionChanged'; collection: Collection }
  /** L'arbre a changé, par nous ou de l'extérieur : le relire. */
  | { type: 'treeChanged'; collection: CollectionId }
  /** Le fichier a changé, a été renommé ou a disparu. `doc.state` dit s'il y a conflit. */
  | { type: 'docChanged'; doc: Doc }
  /** Une valeur ou un choix d'environnement a changé : relire variables, aperçu et jeton. */
  | { type: 'variablesChanged'; collection: CollectionId }
  | { type: 'vaultChanged'; vault: Vault }
  /** `at` : temps écoulé depuis le début de l'envoi. Une série en annonce une quand elle commence, ses questions posées. */
  | { type: 'sendProgress'; send: SendId; phase: Phase; at: number }
  /** Valeurs `{{?…}}` d'une requête qu'un script appelle pendant cet envoi (`request`, son chemin sans `.yml`). Répondre par `sendAnswer`. */
  | { type: 'sendQuestion'; send: SendId; request: string; names: Array<string> }
  /** Une requête d'une série est finie, ou n'a pas joué. Avec plusieurs itérations de front, dans n'importe quel ordre entre elles. */
  | { type: 'seriesEntry'; send: SendId; entry: SeriesEntry }
  /** Fichiers d'un import qui dure, plusieurs fois par seconde. */
  | { type: 'importProgress'; plan: ImportId; written: number; total: number }
  /** Échec d'une tâche de fond, à montrer sans fermer l'application. */
  | { type: 'backgroundFailure'; failure: Failure }
  /** La fenêtre va se fermer : confier les dernières frappes, puis appeler `appQuit` avec ce rang. */
  | { type: 'closing'; rank: number }
