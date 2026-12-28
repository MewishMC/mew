// The codes theme.css gives a readable colour to (--bc-0 … --bc-w). The light
// and dark palettes live there, so a coded name reads the same in every tool
// and follows the theme instead of Minecraft's dark-screen colours.
// 0-9, a-f, then Bedrock's extra colour codes g-j, m, n, p, q, s-w. The format
// codes k, l, o and r are handled separately and are not colours.
const BEDROCK_CODES = new Set('0123456789abcdefghijmnpqstuvw'.split(''))

function escapeHtml(str) {
  return str
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
}

export function parseBedrockCodes(text) {
  if (!text) return ''

  let result = ''
  let currentCode = null
  let isBold = false
  let isItalic = false
  let i = 0

  while (i < text.length) {
    const ch = text[i]

    if (ch === '\u00A7' && i + 1 < text.length) {
      const code = text[i + 1].toLowerCase()

      if (BEDROCK_CODES.has(code)) {
        if (currentCode || isBold || isItalic) result += '</span>'
        currentCode = code
        isBold = false
        isItalic = false
        result += `<span style="${colorStyle(currentCode)}">`
        i += 2
        continue
      }

      if (code === 'l') {
        if (currentCode || isBold || isItalic) result += '</span>'
        isBold = true
        const style = buildStyle(currentCode, isBold, isItalic)
        result += `<span style="${style}">`
        i += 2
        continue
      }

      if (code === 'o') {
        if (currentCode || isBold || isItalic) result += '</span>'
        isItalic = true
        const style = buildStyle(currentCode, isBold, isItalic)
        result += `<span style="${style}">`
        i += 2
        continue
      }

      if (code === 'k') {
        i += 2
        continue
      }

      if (code === 'r') {
        if (currentCode || isBold || isItalic) result += '</span>'
        currentCode = null
        isBold = false
        isItalic = false
        i += 2
        continue
      }

      result += escapeHtml(ch)
      i++
      continue
    }

    if (ch === '\n') {
      result += '<br>'
      i++
      continue
    }

    result += escapeHtml(ch)
    i++
  }

  if (currentCode || isBold || isItalic) result += '</span>'

  return result
}

function colorStyle(code) {
  return `color:var(--bc-${code})`
}

function buildStyle(code, bold, italic) {
  const parts = []
  if (code) parts.push(colorStyle(code))
  if (bold) parts.push('font-weight:bold')
  if (italic) parts.push('font-style:italic')
  return parts.join(';')
}
