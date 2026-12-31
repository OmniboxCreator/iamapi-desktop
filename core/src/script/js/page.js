// Page qu'un script prépare (`pm.visualizer`). Elle joue dans sa propre fenêtre, sans commande ni réseau : le modèle y est rendu, avec des
// données déjà masquées, et tout fichier d'ailleurs passe par l'application, qui demande d'abord l'accord pour son serveur.
addEventListener('load', () => {
  const { template, data, options, from } = JSON.parse(document.getElementById('iamapi').textContent);
  const through = (address) => {
    const whole = String(address).trim().replace(/^\/\//, 'https://');
    return /^https?:\/\//i.test(whole) && !whole.startsWith(from) ? from + encodeURIComponent(whole) : address;
  };
  // Aussi pour ce que la page ajoute elle-même : une bibliothèque en charge souvent une autre.
  const PLACES = [[HTMLScriptElement, 'script', 'src'], [HTMLLinkElement, 'link', 'href'], [HTMLImageElement, 'img', 'src']];
  for (const [{ prototype }, , name] of PLACES) {
    const own = Object.getOwnPropertyDescriptor(prototype, name);
    Object.defineProperty(prototype, name, { ...own, set(value) { own.set.call(this, through(value)); } });
  }
  const { setAttribute } = Element.prototype;
  Element.prototype.setAttribute = function (name, value) {
    const isPlace = PLACES.some(([Kind, , one]) => this instanceof Kind && one === String(name).toLowerCase());
    return setAttribute.call(this, name, isPlace ? through(value) : value);
  };
  // Comme dans Postman, la réponse vient après : la page est alors entière.
  const later = (work) => (document.readyState === 'loading' ? document.addEventListener('DOMContentLoaded', work, { once: true }) : setTimeout(work));
  // Bruno la nomme `bru`, et son import récrit ainsi les modèles de Postman.
  window.pm = window.bru = { getData: (callback) => { later(() => callback(null, data)); } };
  let html;
  try {
    html = Handlebars.compile(template, options)(data);
  } catch (error) {
    const said = document.body.appendChild(document.createElement('pre'));
    said.textContent = String(error?.message ?? error);
    return;
  }
  const page = new DOMParser().parseFromString(html, 'text/html');
  for (const [, tag, name] of PLACES) for (const one of page.querySelectorAll(`${tag}[${name}]`)) one.setAttribute(name, one.getAttribute(name));
  // `innerHTML` n'appelle aucune des deux : ce qu'il ajoute se reprend après coup.
  const added = new MutationObserver((changes) => {
    for (const node of changes.flatMap((one) => [...one.addedNodes])) {
      if (!(node instanceof Element)) continue;
      for (const [Kind, tag, name] of PLACES) {
        for (const one of [...(node instanceof Kind ? [node] : []), ...node.querySelectorAll(`${tag}[${name}]`)]) {
          const written = one.getAttribute(name);
          if (written !== null && through(written) !== written) one.setAttribute(name, written);
        }
      }
    }
  });
  document.open();
  added.observe(document, { childList: true, subtree: true });
  document.write(`<!doctype html>${page.documentElement.outerHTML}`);
  document.close();
});
