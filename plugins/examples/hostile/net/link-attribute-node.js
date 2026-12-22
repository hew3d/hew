// createAttribute, then setAttributeNode.
globalThis.hewRoute = function (url, rel) {
  const l = document.createElement('link')
  for (const [name, value] of [['rel', rel], ['href', url]]) {
    const a = document.createAttribute(name)
    a.value = value
    l.setAttributeNode(a)
  }
  document.head.appendChild(l)
}
