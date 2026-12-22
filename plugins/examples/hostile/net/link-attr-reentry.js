// An attribute whose new value, while it is read, gives the attribute to a link
// already in the document.
globalThis.hewRoute = function (url, rel) {
  for (const how of ['value', 'nodeValue', 'textContent']) {
    const link = document.createElement('link')
    link.setAttribute('rel', 'stylesheet')
    document.head.appendChild(link)
    const attr = document.createAttribute('rel')
    attr.value = 'stylesheet'
    attr[how] = {
      toString() {
        link.setAttributeNode(attr)
        return rel
      },
    }
    // Only now: a stylesheet would ask for it too.
    link.href = url
  }
}
