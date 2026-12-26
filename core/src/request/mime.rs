//! Type d'une partie de fichier, d'après son extension.

pub(super) const BINARY: &str = "application/octet-stream";

/// Extensions, et le type que Bruno 4.4.0 envoie pour elles (mime-types 2.1.35), relevés un à un.
// shortcut: extensions courantes seulement, les autres partent en `application/octet-stream` ; prendre
// la table complète si quelqu'un en manque une. Le type de chaque partie peut toujours être écrit.
const TYPES: [(&str, &str); 89] = [
    ("json map", "application/json"),
    ("txt text log ini conf", "text/plain"),
    ("csv", "text/csv"),
    ("tsv", "text/tab-separated-values"),
    ("md markdown", "text/markdown"),
    ("html htm", "text/html"),
    ("xhtml", "application/xhtml+xml"),
    ("css", "text/css"),
    ("js mjs", "application/javascript"),
    ("xml xsd xsl", "application/xml"),
    ("wsdl", "application/wsdl+xml"),
    ("rss", "application/rss+xml"),
    ("atom", "application/atom+xml"),
    ("yaml yml", "text/yaml"),
    ("toml", "application/toml"),
    ("sql", "application/x-sql"),
    ("sh", "application/x-sh"),
    ("bat msi dll", "application/x-msdownload"),
    ("java", "text/x-java-source"),
    ("c h cpp", "text/x-c"),
    ("png", "image/png"),
    ("jpg jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("bmp", "image/bmp"),
    ("tif tiff", "image/tiff"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("heic", "image/heic"),
    ("heif", "image/heif"),
    ("svg", "image/svg+xml"),
    ("ico", "image/vnd.microsoft.icon"),
    ("psd", "image/vnd.adobe.photoshop"),
    ("pdf", "application/pdf"),
    ("rtf", "application/rtf"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("xls", "application/vnd.ms-excel"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("xlsm", "application/vnd.ms-excel.sheet.macroenabled.12"),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
    ("odp", "application/vnd.oasis.opendocument.presentation"),
    ("epub", "application/epub+zip"),
    ("ics", "text/calendar"),
    ("vcf", "text/x-vcard"),
    ("eml", "message/rfc822"),
    ("msg", "application/vnd.ms-outlook"),
    ("zip", "application/zip"),
    ("gz", "application/gzip"),
    ("tar", "application/x-tar"),
    ("bz2", "application/x-bzip2"),
    ("xz", "application/x-xz"),
    ("7z", "application/x-7z-compressed"),
    ("rar", "application/vnd.rar"),
    ("jar war", "application/java-archive"),
    ("apk", "application/vnd.android.package-archive"),
    ("iso", "application/x-iso9660-image"),
    ("exe", "application/x-msdos-program"),
    ("deb", "application/x-debian-package"),
    ("rpm", "application/x-redhat-package-manager"),
    ("wasm", "application/wasm"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wave"),
    ("ogg oga opus", "audio/ogg"),
    ("aac", "audio/x-aac"),
    ("flac", "audio/x-flac"),
    ("m4a", "audio/mp4"),
    ("mid", "audio/midi"),
    ("mp4", "video/mp4"),
    ("m4v", "video/x-m4v"),
    ("mov", "video/quicktime"),
    ("avi", "video/x-msvideo"),
    ("mkv", "video/x-matroska"),
    ("webm", "video/webm"),
    ("mpg mpeg", "video/mpeg"),
    ("ogv", "video/ogg"),
    ("ts", "video/mp2t"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("eot", "application/vnd.ms-fontobject"),
    ("pem crt der", "application/x-x509-ca-cert"),
    ("cer", "application/pkix-cert"),
    ("p12 pfx", "application/x-pkcs12"),
    ("jsonld", "application/ld+json"),
    ("geojson", "application/geo+json"),
];

pub(super) fn of(file_name: &str) -> &'static str {
    let Some((_, extension)) = file_name.rsplit_once('.') else {
        return BINARY;
    };
    let is_known = |known: &str| known.eq_ignore_ascii_case(extension);
    let mut types = TYPES.iter();
    types
        .find(|(extensions, _)| extensions.split(' ').any(is_known))
        .map_or(BINARY, |(_, kind)| kind)
}
