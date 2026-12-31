use std::{
    io::{Cursor, Write},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, Rgb, RgbImage,
    codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder},
};

#[path = "comum/png.rs"]
mod png_sintetico;
use png_sintetico::{png, zlib_zeros};

fn tratar(dados: &[u8], modo: &str) -> Output {
    tratar_ate(dados, modo, 1)
}

fn tratar_ate(dados: &[u8], modo: &str, max_mb: u32) -> Output {
    let inicio = Instant::now();
    let mut filho = Command::new("/usr/bin/timeout")
        .args([
            "-k",
            "1s",
            "15s",
            "/bin/sh",
            "-c",
            "ulimit -v 1048576 && exec \"$1\" tratar-imagem \"$2\"",
            "lastro",
            env!("CARGO_BIN_EXE_lastro"),
            modo,
        ])
        .env("ANEXO_MAX_MB", max_mb.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    filho.stdin.take().unwrap().write_all(dados).unwrap();
    let saida = filho.wait_with_output().unwrap();
    assert!(inicio.elapsed() < Duration::from_secs(17));
    saida
}

fn exif() -> Vec<u8> {
    [
        b"II\x2a\0\x08\0\0\0\x02\0".as_slice(),
        b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0",
        b"\x25\x88\x04\0\x01\0\0\0\x26\0\0\0",
        b"\0\0\0\0\x01\0\0\0\x01\0\x04\0\0\0\x02\x03\0\0\0\0\0\0",
    ]
    .concat()
}

#[test]
fn processo_real_aplica_exif_e_remove_gps_nos_tres_formatos() {
    let pixels = RgbImage::from_fn(24, 16, |x, y| {
        if x < 8 && y < 8 {
            Rgb([245, 20, 20])
        } else {
            Rgb([0, 0, 0])
        }
    });
    for (formato, tag) in [
        (ImageFormat::Png, 1),
        (ImageFormat::Jpeg, 2),
        (ImageFormat::WebP, 3),
    ] {
        let mut bytes = Vec::new();
        fn gravar(mut encoder: impl ImageEncoder, pixels: &RgbImage) {
            encoder.set_exif_metadata(exif()).unwrap();
            encoder
                .write_image(pixels.as_raw(), 24, 16, image::ExtendedColorType::Rgb8)
                .unwrap();
        }
        match formato {
            ImageFormat::Png => gravar(PngEncoder::new(&mut bytes), &pixels),
            ImageFormat::Jpeg => gravar(JpegEncoder::new_with_quality(&mut bytes, 90), &pixels),
            ImageFormat::WebP => gravar(WebPEncoder::new_lossless(&mut bytes), &pixels),
            _ => unreachable!(),
        }
        let saida = tratar(&bytes, "original");
        assert!(saida.status.success(), "{formato:?}: {:?}", saida.stderr);
        assert_eq!(&saida.stdout[..9], &[tag, 0, 0, 0, 16, 0, 0, 0, 24]);
        let mut decoder = image::ImageReader::with_format(Cursor::new(&saida.stdout[9..]), formato)
            .into_decoder()
            .unwrap();
        assert!(decoder.exif_metadata().unwrap().is_none());
        let tratado = DynamicImage::from_decoder(decoder).unwrap().to_rgb8();
        assert!(tratado.get_pixel(12, 3).0[0] > 200);
        assert!(tratado.get_pixel(3, 3).0[0] < 40);
    }
}

#[test]
fn processo_real_recusa_arquivos_invalidos_e_imagem_acima_do_limite() {
    let mut png = Cursor::new(Vec::new());
    DynamicImage::new_luma8(4100, 10000)
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    for dados in [png.get_ref().as_slice(), b"\x89PNG\r\n\x1a\n", b"<svg/>"] {
        let saida = tratar(dados, "original");
        assert_eq!(saida.status.code(), Some(1));
        assert!(saida.stdout.is_empty());
    }
}

#[test]
fn processo_do_pacote_preserva_jpeg_limpo_e_normaliza_os_demais() {
    let imagem = DynamicImage::new_rgb8(8, 8);
    let mut limpo = Vec::new();
    JpegEncoder::new_with_quality(&mut limpo, 90)
        .encode_image(&imagem)
        .unwrap();
    let saida = tratar(&limpo, "pacote");
    assert!(saida.status.success());
    assert_eq!(&saida.stdout[9..], limpo);

    let mut com_exif = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut com_exif, 90);
    encoder.set_exif_metadata(exif()).unwrap();
    encoder.encode_image(&imagem).unwrap();
    let mut com_final = limpo.clone();
    com_final.extend_from_slice(b"teste");
    for entrada in [com_exif, com_final] {
        let saida = tratar(&entrada, "pacote");
        assert!(saida.status.success());
        assert_eq!(&saida.stdout[9..], limpo);
    }
}

#[test]
fn processo_real_recusa_bombas_de_tamanho_declarado() {
    let png = png(60_000, 60_000, &[], &zlib_zeros(8 * (1 + 8 * 4)));
    // Assinatura 0x2f e, em 14 bits cada, largura e altura menos um: 16384x16384.
    let webp = [
        b"RIFF\x16\0\0\0WEBPVP8L\x0a\0\0\0\x2f".as_slice(),
        &(16383u32 | 16383 << 14).to_le_bytes(),
        &[0; 5],
    ]
    .concat();
    // SOI, SOF0 de 65535x65535 com três componentes e EOI.
    let jpeg =
        b"\xff\xd8\xff\xc0\0\x11\x08\xff\xff\xff\xff\x03\x01\x22\0\x02\x11\x01\x03\x11\x01\xff\xd9";
    for (nome, dados) in [("png", &png[..]), ("webp", &webp), ("jpeg", jpeg)] {
        let saida = tratar(dados, "original");
        assert_eq!(saida.status.code(), Some(1), "{nome}: {:?}", saida.stderr);
        assert!(saida.stdout.is_empty(), "{nome}");
    }
}

#[test]
fn processo_real_contem_perfil_icc_que_expande_para_600_mb() {
    // Nome do perfil, fim do nome, método 0 (zlib).
    let perfil = [b"a\0\0".as_slice(), &zlib_zeros(600 << 20)].concat();
    let dados = png(8, 8, &[(b"iCCP", &perfil)], &zlib_zeros(8 * (1 + 8 * 4)));
    let saida = tratar_ate(&dados, "original", 10);
    // 0 aceita, 1 recusa; 124, 137 ou sinal seriam o prazo ou a memória estourando.
    match saida.status.code() {
        Some(0) => {
            let mut decoder =
                image::ImageReader::with_format(Cursor::new(&saida.stdout[9..]), ImageFormat::Png)
                    .into_decoder()
                    .unwrap();
            assert!(decoder.icc_profile().unwrap().is_none());
        }
        Some(1) => assert!(saida.stdout.is_empty()),
        outro => panic!("{outro:?}: {:?}", saida.stderr),
    }
}
