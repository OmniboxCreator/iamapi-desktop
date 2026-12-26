// Rapport d'import : comptes et filtre. Fonctions pures.

import type { ImportLine, ImportStatus } from './api'

/** Requêtes du rapport, par issue, et le reste : dossiers, environnements, scripts, exemples. */
export function countRequests(lines: Array<ImportLine>): Record<ImportStatus | 'all' | 'others', number> {
  const counts = { converted: 0, degraded: 0, ignored: 0, all: 0, others: 0 }
  for (const { request, status } of lines) {
    if (!request) counts.others++
    else {
      counts[status]++
      counts.all++
    }
  }
  return counts
}

export type Filter = 'all' | ImportStatus
export const linesOf = (lines: Array<ImportLine>, filter: Filter) => (filter === 'all' ? lines : lines.filter(({ status }) => status === filter))
