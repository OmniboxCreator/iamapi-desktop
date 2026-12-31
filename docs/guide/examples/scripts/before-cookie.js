const base = bru.getEnvVar('baseUrl')

await bru.cookies.jar().setCookie(base, 'theme', 'dark')
