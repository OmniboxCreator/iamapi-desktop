// Sert dist-fake/ comme le fait Tauri : même CSP, lue dans tauri.conf.json, et un nonce neuf par page.
// Sous /dist/ : la vraie construction, celle qui est livrée.
//   node tests/server.mjs [port]   (0 : port libre ; l'adresse est affichée)
import { randomBytes } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { extname, join, normalize } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('..', import.meta.url))
const config = JSON.parse(await readFile(join(root, 'src-tauri/tauri.conf.json'), 'utf8'))
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css' }

export function policy(nonce) {
  const csp = config.app.security.csp
  const withNonce = (name, value) => (name === 'style-src' || name === 'script-src' ? `${value} 'nonce-${nonce}'` : value)
  return Object.entries(csp)
    .map(([name, value]) => `${name} ${withNonce(name, value)}`)
    .join('; ')
}

const server = createServer(async (request, response) => {
  const path = normalize(new URL(request.url ?? '/', 'http://x').pathname)
  const [, dir = 'dist-fake', rest = path] = path.match(/^\/(dist)(\/.*)$/) ?? []
  const name = rest === '/' ? '/index.html' : rest
  // Demandée par le navigateur lui-même, jamais par l'application.
  if (path === '/favicon.ico') return response.writeHead(204).end()
  try {
    let content = await readFile(join(root, dir, name))
    const headers = { 'content-type': TYPES[extname(name)] ?? 'application/octet-stream', 'cache-control': 'no-store' }
    if (extname(name) === '.html') {
      const nonce = randomBytes(16).toString('base64')
      headers['content-security-policy'] = policy(nonce)
      content = Buffer.from(String(content).replace(/<(style|script)\b/g, `<$1 nonce="${nonce}"`))
    }
    response.writeHead(200, headers).end(content)
  } catch {
    response.writeHead(404).end()
  }
})
server.listen(Number(process.argv[2] ?? 4173), '127.0.0.1', () => console.log(`http://127.0.0.1:${server.address().port}/`))
