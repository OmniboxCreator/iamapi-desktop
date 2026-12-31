// pm.visualizer : un modèle Handlebars et ses données, à voir depuis l'onglet des résultats.
const pmVisualizer = {
  set: (template, data, options) => bru.visualize('html', { template, data, options }),
  clear: () => bru.clearVisualizations(),
};
