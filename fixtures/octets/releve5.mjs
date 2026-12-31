// Envoie avec le vrai `bru` les requêtes signées du corpus et les cas de cas5.json. L'heure, le nonce et le port entrent dans
// la signature : le relevé garde donc l'hôte, et les tests refont le calcul avec ce que Bruno a pris.
//   node releve5.mjs <dossier de la CLI> <dossier fixtures> <sortie.json>
import { execFile } from 'node:child_process';
import { generateKeyPairSync } from 'node:crypto';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [cli, fixtures, sortie] = process.argv.slice(2).map((chemin) => resolve(chemin));
let recu = [];
const serveur = createServer((socket) => {
  let octets = Buffer.alloc(0);
  let rendu = false;
  socket.on('error', () => {});
  socket.on('data', (morceau) => {
    octets = Buffer.concat([octets, morceau]);
    clearTimeout(socket.fin);
    socket.fin = setTimeout(() => {
      if (rendu) return;
      rendu = true;
      recu.push(octets.toString('latin1'));
      socket.end('HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok');
    }, 150);
  });
});
await new Promise((pret) => serveur.listen(0, '127.0.0.1', pret));
const hote = `127.0.0.1:${serveur.address().port}`;

const racine = mkdtempSync(join(tmpdir(), 'iamapi-releve-'));
process.on('exit', () => rmSync(racine, { recursive: true, force: true }));
// Clé tirée pour ce relevé, sans autre usage. Les tests la relisent ici : une signature RSA se refait à l'identique.
const { privateKey: cle } = generateKeyPairSync('rsa', { modulusLength: 2048, privateKeyEncoding: { type: 'pkcs8', format: 'pem' }, publicKeyEncoding: { type: 'spki', format: 'pem' } });
// Jamais le vrai dossier ~/.aws.
const profils = join(racine, 'profils');
writeFileSync(profils, '[atelier]\naws_access_key_id = AKIAPROFIL\naws_secret_access_key = secret-du-profil\naws_session_token = jeton-du-profil\n');
const env = { ...process.env, AWS_SHARED_CREDENTIALS_FILE: profils, AWS_CONFIG_FILE: join(racine, 'absent'), AWS_EC2_METADATA_DISABLED: 'true' };
const lancer = async (dossier, args) => {
  recu = [];
  const dit = await new Promise((fini) =>
    execFile(process.execPath, [join(cli, 'node_modules/@usebruno/cli/bin/bru.js'), 'run', ...args], { cwd: dossier, timeout: 20000, env }, (_, out, err) => fini(out + err)));
  if (recu.length !== 1) throw new Error(`${args} : ${recu.length} requêtes reçues\n${dit}`);
  return recu[0];
};
const variables = (paires) => Object.entries(paires).flatMap(([nom, valeur]) => ['--env-var', `${nom}=${valeur}`]);
const fichiers = (dossier) => {
  mkdirSync(join(dossier, 'fichiers'), { recursive: true });
  writeFileSync(join(dossier, 'fichiers/cle.pem'), cle);
};

const boutique = join(racine, 'boutique');
cpSync(join(fixtures, 'collections/boutique'), boutique, { recursive: true });
fichiers(boutique);
// Sans ses scripts : ils ajoutent un en-tête, et ne sont pas l'objet de ce relevé.
const { parse } = createRequire(join(cli, 'node_modules/@usebruno/filestore/'))('yaml');
const principal = parse(readFileSync(join(boutique, 'opencollection.yml'), 'utf8'));
delete principal.request.scripts;
writeFileSync(join(boutique, 'opencollection.yml'), JSON.stringify(principal));
const secrets = ['aws_id', 'aws_secret', 'aws_session', 'akamai_acces', 'akamai_client', 'akamai_secret', 'jeton', 'oauth1_secret', 'oauth1_jeton_secret', 'mot_de_passe'];
const valeurs = Object.fromEntries(secrets.map((nom) => [nom, `v-${nom}`]));
const corpus = {};
for (const nom of ['AWS v4', 'Akamai EdgeGrid', 'OAuth 1', 'OAuth 1 par clé RSA', 'WSSE']) {
  corpus[nom] = await lancer(boutique, [`Authentifications/${nom}.yml`, ...variables({ host: `http://${hote}`, ...valeurs })]);
}
const cas = {};
const lus = JSON.parse(readFileSync(join(fixtures, 'octets/cas5.json'), 'utf8').replaceAll('HOTE', hote));
for (const [rang, un] of lus.entries()) {
  const dossier = join(racine, String(rang));
  fichiers(dossier);
  const ecrire = (chemin, objet) => writeFileSync(join(dossier, chemin), JSON.stringify(objet));
  ecrire('opencollection.yml', { opencollection: '1.0.0', info: { name: 'c' } });
  if (un.http.auth.privateKey?.value === 'CLE') un.http.auth.privateKey.value = cle;
  ecrire('r.yml', { info: { name: 'r', type: 'http', seq: 1 }, http: un.http });
  cas[un.nom] = await lancer(dossier, ['r.yml']);
}
// La clé et ce qu'elle signe vont dans un fichier à part, que le dépôt public n'a pas.
const partie = (paires, rsa) => Object.fromEntries(Object.entries(paires).filter(([nom]) => /rsa/i.test(nom) === rsa));
const ecrireReleve = (chemin, objet) => writeFileSync(chemin, JSON.stringify(objet, null, 1) + '\n');
ecrireReleve(sortie, { hote, corpus: partie(corpus, false), cas: partie(cas, false) });
ecrireReleve(sortie.replace(/\.json$/, '-rsa.json'), { cle, corpus: partie(corpus, true), cas: partie(cas, true) });
serveur.close();
