// Envoie avec le vrai `bru` les requêtes OAuth 2.0 du corpus et les cas de cas4.json, et note tout ce que reçoit un
// serveur local, dans l'ordre : demandes de jeton et redirections comprises.
//   node releve4.mjs <dossier de la CLI> <dossier fixtures> <sortie.json>
import { execFile } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [cli, fixtures, sortie] = process.argv.slice(2).map((chemin) => resolve(chemin));
const OK = 'HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok';
let recu = [];
let reponses = {};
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
      const texte = octets.toString('latin1');
      recu.push(texte);
      const chemin = texte.split(' ')[1].split('?')[0];
      socket.end(reponses[chemin] ?? OK);
    }, 150);
  });
});
await new Promise((pret) => serveur.listen(0, '127.0.0.1', pret));
const hote = `127.0.0.1:${serveur.address().port}`;
const { jeton, cas } = JSON.parse(readFileSync(join(fixtures, 'octets/cas4.json'), 'utf8').replaceAll('HOTE', hote));

const racine = mkdtempSync(join(tmpdir(), 'iamapi-releve-'));
// Même après une erreur.
process.on('exit', () => rmSync(racine, { recursive: true, force: true }));
const resultat = {};
const lancer = async (nom, dossier, args) => {
  recu = [];
  await new Promise((fini) =>
    execFile(process.execPath, [join(cli, 'node_modules/@usebruno/cli/bin/bru.js'), 'run', ...args], { cwd: dossier, timeout: 20000 }, fini));
  resultat[nom] = recu.map((un) => un.replaceAll(hote, 'HOTE'));
};
const variables = (paires) => Object.entries(paires).flatMap(([nom, valeur]) => ['--env-var', `${nom}=${valeur}`]);

const boutique = join(racine, 'boutique');
cpSync(join(fixtures, 'collections/boutique'), boutique, { recursive: true });
// Sans ses scripts : ils ajoutent un en-tête, et ne sont pas l'objet de ce relevé.
const { parse } = createRequire(join(cli, 'node_modules/@usebruno/filestore/'))('yaml');
const principal = parse(readFileSync(join(boutique, 'opencollection.yml'), 'utf8'));
delete principal.request.scripts;
writeFileSync(join(boutique, 'opencollection.yml'), JSON.stringify(principal));
const oauth = 'Authentifications/OAuth 2';
for (const nom of readdirSync(join(boutique, oauth)).sort()) {
  if (nom === 'folder.yml') continue;
  reponses = { '/jeton': jeton };
  const base = { host: `http://${hote}`, sso: `http://${hote}`, oauth2_secret: 'v-oauth2_secret', mot_de_passe: 'v-mot_de_passe' };
  await lancer(`corpus ${nom}`, boutique, [join(oauth, nom), ...variables(base)]);
}
for (const [rang, un] of cas.entries()) {
  const dossier = join(racine, String(rang));
  mkdirSync(join(dossier, 'environments'), { recursive: true });
  const ecrire = (chemin, objet) => writeFileSync(join(dossier, chemin), JSON.stringify(objet));
  ecrire('opencollection.yml', { opencollection: '1.0.0', info: { name: 'c' } });
  ecrire('environments/e.yml', { name: 'e', variables: Object.entries(un.vars ?? {}).map(([name, value]) => ({ name, value })) });
  ecrire('r.yml', { info: { name: 'r', type: 'http', seq: 1 }, http: un.http });
  reponses = { '/jeton': jeton, ...un.reponses };
  await lancer(un.nom, dossier, ['-r', '--env', 'e', ...variables({ base: `http://${hote}` })]);
}
writeFileSync(sortie, JSON.stringify(resultat, null, 1) + '\n');
serveur.close();
