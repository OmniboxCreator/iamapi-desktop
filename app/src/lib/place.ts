/** Place un calque près d'un élément, dans la fenêtre : dessous s'il y tient, sauf `isAbove`. Par le CSSOM : la CSP refuse tout attribut `style`. */
export function placeNear(layer: HTMLElement, anchor: DOMRect, gap: number, isAbove = false) {
  const { width, height } = layer.getBoundingClientRect()
  const left = Math.max(6, Math.min(anchor.left, innerWidth - width - 6))
  const isBelow = !(isAbove && anchor.top >= height + gap) && anchor.bottom + gap + height <= innerHeight
  layer.style.left = `${left}px`
  layer.style.top = `${isBelow ? anchor.bottom + gap : Math.max(6, anchor.top - height - gap)}px`
}
