// Horaires de bureau. Les intervalles sont larges, pour ne dépendre ni du jour ni de l'heure ; les autres sont dans les essais. Windows
// répond toujours « non » à dateRange et à timeRange.
//= http://semaine.exemple.org/ -> PROXY oui.test:1
//~ http://jour.exemple.org/ -> PROXY oui.test:1
//~ http://annee.exemple.org/ -> PROXY non.test:1
//~ http://annees.exemple.org/ -> PROXY oui.test:1
//~ http://heures.exemple.org/ -> PROXY oui.test:1
//~ http://universel.exemple.org/ -> PROXY oui.test:1
function FindProxyForURL(url, host) {
  var vrai = false
  if (shExpMatch(host, 'semaine.*')) vrai = weekdayRange('SUN', 'SAT')
  if (shExpMatch(host, 'jour.*')) vrai = dateRange(1, 31)
  if (shExpMatch(host, 'annee.*')) vrai = dateRange(1995)
  if (shExpMatch(host, 'annees.*')) vrai = dateRange(1995, 2095)
  if (shExpMatch(host, 'heures.*')) vrai = timeRange(0, 0, 0, 23, 59, 59)
  if (shExpMatch(host, 'universel.*')) vrai = weekdayRange('SUN', 'SAT', 'GMT') && timeRange(0, 23, 'GMT')
  return vrai ? 'PROXY oui.test:1' : 'PROXY non.test:1'
}
