// A volta de uma janela que ficou minimizada: a tela foi fechada e nasce de
// novo, por cima de uma foto da ultima tela que o motor pinta na janela
// (foto.rs). Para a troca nao aparecer, a tela fica invisivel ate estar
// montada, com capas e na mesma rolagem, e entra sem animacao.

const CHAVE = 'volta-rolagem'
/** Quanto esperar pelas capas antes de aparecer sem elas. */
const PRAZO_CAPAS = 400

const naVolta = () => (window as any).__VOLTA__ === true
let folha: CSSStyleSheet | undefined

export function esconderAteProntaNaVolta() {
  if (!naVolta()) return
  folha = new CSSStyleSheet()
  // O fundo do `body` pinta a janela toda, por fora da opacidade dele.
  folha.replaceSync('html, body { background: transparent !important; } body { opacity: 0 !important; }')
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, folha]
}

const conteudo = () => document.querySelector<HTMLElement>('.conteudo')

/** Chamado ao esconder a janela. A tela pode ser fechada logo depois. */
export function guardarRolagem() {
  localStorage.setItem(CHAVE, String(conteudo()?.scrollTop ?? 0))
}

export async function revelar() {
  if (!folha) return
  conteudo()?.scrollTo({ top: Number(localStorage.getItem(CHAVE)) || 0, behavior: 'instant' })
  await capasAVista()
  for (const a of document.getAnimations()) {
    // As que nao tem fim (barras da faixa tocando) recusam: seguem andando.
    try { a.finish() } catch {}
  }
  document.adoptedStyleSheets = document.adoptedStyleSheets.filter((f) => f !== folha)
  folha = undefined
}

function capasAVista() {
  const imagens = [...document.images].filter((i) => {
    const r = i.getBoundingClientRect()
    return r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth
  })
  return Promise.race([
    Promise.allSettled(imagens.map((i) => i.decode())),
    new Promise((ok) => setTimeout(ok, PRAZO_CAPAS)),
  ])
}
