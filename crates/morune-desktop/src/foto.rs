//! A foto da ultima tela, para a janela nunca voltar vazia.
//!
//! Minimizada ha mais de 10 s, a tela e fechada para soltar a memoria, e
//! refaze-la na volta leva de 0,5 a 2 s. Nesse meio-tempo a janela aparecia
//! transparente. Agora a tela e fotografada ao minimizar; na volta a foto e
//! pintada na propria janela, por baixo da tela que esta nascendo, e sai quando
//! a tela avisa que desenhou.
//!
//! A foto guarda a transparencia: no tema de vidro o acrilico segue aparecendo.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use webview2_com::CapturePreviewCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
};
use windows::core::Interface;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetDCEx, PatBlt, ReleaseDC, SetStretchBltMode, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLACKNESS, DCX_CACHE, DIB_RGB_COLORS, HALFTONE, HDC, SRCCOPY,
};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SHCreateMemStream, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, WM_ERASEBKGND, WM_NCDESTROY};
use windows_core_webview::Interface as InterfaceWebview;

const SUBCLASS_ID: usize = 0x464f_544f; // "FOTO"

struct Foto {
    largura: i32,
    altura: i32,
    /// BGRA com a cor ja multiplicada pelo alfa, de cima para baixo.
    pixels: Vec<u8>,
}

static FOTO: Mutex<Option<Foto>> = Mutex::new(None);
/// Muda a cada foto pedida ou descartada: a que chega atrasada, depois de a
/// janela ja ter voltado, nao vale mais.
static PEDIDO: AtomicU64 = AtomicU64::new(0);

/// Joga fora a foto guardada e a que ainda estiver a caminho.
pub fn descartar() {
    let _ = retirar();
}

fn retirar() -> Option<Foto> {
    let mut foto = FOTO.lock().unwrap_or_else(PoisonError::into_inner);
    PEDIDO.fetch_add(1, Ordering::Relaxed);
    foto.take()
}

fn guardar(nova: Foto, pedido: u64) {
    let mut foto = FOTO.lock().unwrap_or_else(PoisonError::into_inner);
    let vale = PEDIDO.load(Ordering::Relaxed) == pedido;
    tracing::debug!(
        vale,
        largura = nova.largura,
        altura = nova.altura,
        "foto da tela pronta"
    );
    if vale {
        *foto = Some(nova);
    }
}

/// Fotografa a tela. `depois` roda na linha principal quando a captura termina,
/// ou nunca, se o WebView2 nao responder: quem chama precisa do proprio prazo.
///
/// # Safety
/// `core` precisa estar vivo e a chamada ser feita na linha da tela.
pub unsafe fn tirar(core: &ICoreWebView2, depois: impl FnOnce() + 'static) -> anyhow::Result<()> {
    descartar();
    let pedido = PEDIDO.load(Ordering::Relaxed);
    // SAFETY: sem conteudo inicial, o fluxo nasce vazio e cresce sozinho.
    let fluxo = unsafe { SHCreateMemStream(None) }
        .ok_or_else(|| anyhow::anyhow!("sem memoria para a foto"))?;
    // O webview2-com usa outra versao do pacote `windows`; a interface COM e a
    // mesma, entao so o tipo em volta do ponteiro muda.
    // SAFETY: `into_raw` entrega a referencia, e `from_raw` fica com ela.
    let fluxo_wv =
        unsafe { windows_webview::Win32::System::Com::IStream::from_raw(fluxo.clone().into_raw()) };
    let pronto = CapturePreviewCompletedHandler::create(Box::new(move |resultado| {
        match resultado {
            // Decodificar leva dezenas de ms: fora da linha principal.
            Ok(()) => match ler(&fluxo) {
                Ok(png) => {
                    std::thread::spawn(move || match decodificar(&png) {
                        Ok(foto) => guardar(foto, pedido),
                        Err(error) => tracing::warn!(%error, "foto da tela ilegivel"),
                    });
                }
                Err(error) => tracing::warn!(%error, "nao consegui ler a foto da tela"),
            },
            Err(error) => tracing::warn!(%error, "o WebView2 nao fotografou a tela"),
        }
        depois();
        Ok(())
    }));
    // SAFETY: garantido por quem chama.
    unsafe {
        core.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &fluxo_wv,
            &pronto,
        )?
    };
    Ok(())
}

fn ler(fluxo: &IStream) -> anyhow::Result<Vec<u8>> {
    let mut tudo = Vec::new();
    let mut pedaco = vec![0u8; 256 * 1024];
    // SAFETY: fluxo vivo; o ponteiro e o tamanho descrevem `pedaco`.
    unsafe {
        fluxo.Seek(0, STREAM_SEEK_SET, None)?;
        loop {
            let mut lidos = 0u32;
            fluxo
                .Read(
                    pedaco.as_mut_ptr().cast(),
                    pedaco.len() as u32,
                    Some(&mut lidos),
                )
                .ok()?;
            if lidos == 0 {
                return Ok(tudo);
            }
            tudo.extend_from_slice(&pedaco[..lidos as usize]);
        }
    }
}

fn decodificar(png: &[u8]) -> anyhow::Result<Foto> {
    let imagem = image::load_from_memory_with_format(png, image::ImageFormat::Png)?.into_rgba8();
    let (largura, altura) = (imagem.width() as i32, imagem.height() as i32);
    let mut pixels = imagem.into_raw();
    para_bgra_multiplicado(&mut pixels);
    Ok(Foto {
        largura,
        altura,
        pixels,
    })
}

/// O Windows compoe a janela transparente com BGRA e a cor ja multiplicada.
fn para_bgra_multiplicado(rgba: &mut [u8]) {
    for p in rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
        (p[0], p[1], p[2]) = (m(p[2]), m(p[1]), m(p[0]));
    }
}

/// Passa a pintar a foto na janela sempre que o Windows pedir o fundo.
pub fn acompanhar(hwnd: HWND) {
    // SAFETY: HWND vivo da propria janela; o callback nao guarda ponteiro.
    let _ = unsafe { SetWindowSubclass(hwnd, Some(ao_pintar), SUBCLASS_ID, 0) };
}

/// Pinta a foto agora. Sem foto, nao faz nada.
pub fn mostrar(hwnd: HWND) -> bool {
    let pintou = com_dc(hwnd, pintar);
    tracing::debug!(pintou, "foto na janela");
    pintou
}

/// Tira a foto da janela e solta a memoria dela.
pub fn tirar_da_janela(hwnd: HWND) {
    if retirar().is_some() {
        com_dc(hwnd, |dc, l, a| {
            // SAFETY: DC valido durante a chamada. Preto com alfa zero = nada.
            unsafe { PatBlt(dc, 0, 0, l, a, BLACKNESS) }.as_bool()
        });
    }
}

fn com_dc(hwnd: HWND, f: impl FnOnce(HDC, i32, i32) -> bool) -> bool {
    let mut r = RECT::default();
    // SAFETY: HWND vivo; o DC e devolvido no fim. Sem DCX_CLIPCHILDREN, porque
    // a tela que esta nascendo ja cobre a janela inteira.
    unsafe {
        if GetClientRect(hwnd, &mut r).is_err() || r.right <= 0 || r.bottom <= 0 {
            return false;
        }
        let dc = GetDCEx(Some(hwnd), None, DCX_CACHE);
        if dc.is_invalid() {
            return false;
        }
        let ok = f(dc, r.right, r.bottom);
        ReleaseDC(Some(hwnd), dc);
        ok
    }
}

fn pintar(dc: HDC, largura: i32, altura: i32) -> bool {
    let foto = FOTO.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(foto) = foto.as_ref() else {
        return false;
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: foto.largura,
            // Negativa: a primeira linha e a de cima.
            biHeight: -foto.altura,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `pixels` tem largura x altura x 4 bytes, como `info` descreve.
    unsafe {
        if (foto.largura, foto.altura) != (largura, altura) {
            SetStretchBltMode(dc, HALFTONE);
        }
        StretchDIBits(
            dc,
            0,
            0,
            largura,
            altura,
            0,
            0,
            foto.largura,
            foto.altura,
            Some(foto.pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) != 0
    }
}

unsafe extern "system" fn ao_pintar(
    hwnd: HWND,
    mensagem: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _dados: usize,
) -> LRESULT {
    if mensagem == WM_ERASEBKGND && mostrar(hwnd) {
        return LRESULT(1);
    }
    if mensagem == WM_NCDESTROY {
        // SAFETY: mesmo callback e id de `acompanhar`.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(ao_pintar), SUBCLASS_ID) };
    }
    // SAFETY: repassa a mensagem adiante, como recebida.
    unsafe { DefSubclassProc(hwnd, mensagem, wparam, lparam) }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_foto_guarda_a_transparencia_e_troca_a_ordem_das_cores() {
        let mut p = vec![255, 128, 0, 255, 200, 100, 50, 0, 255, 255, 255, 128];
        para_bgra_multiplicado(&mut p);
        assert_eq!(p, [0, 128, 255, 255, 0, 0, 0, 0, 128, 128, 128, 128]);
    }

    #[test]
    fn a_foto_sai_do_png_no_tamanho_certo() {
        let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let foto = decodificar(png.get_ref()).unwrap();
        assert_eq!((foto.largura, foto.altura), (3, 2));
        assert_eq!(foto.pixels.len(), 3 * 2 * 4);
        assert_eq!(foto.pixels[..4], [30, 20, 10, 255]);
    }
}
