//! PNG montado byte a byte, para declarar o que um codificador não declararia.

fn crc32(dados: &[u8]) -> u32 {
    !dados.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())
        })
    })
}

fn chunk(saida: &mut Vec<u8>, tipo: &[u8; 4], dados: &[u8]) {
    saida.extend((dados.len() as u32).to_be_bytes());
    let inicio = saida.len();
    saida.extend(tipo);
    saida.extend(dados);
    saida.extend(crc32(&saida[inicio..]).to_be_bytes());
}

/// PNG RGBA de 8 bits com as dimensões declaradas, os chunks `extras` e o `idat` dado.
pub fn png(largura: u32, altura: u32, extras: &[(&[u8; 4], &[u8])], idat: &[u8]) -> Vec<u8> {
    let mut saida = b"\x89PNG\r\n\x1a\n".to_vec();
    let ihdr = [
        &largura.to_be_bytes()[..],
        &altura.to_be_bytes(),
        &[8, 6, 0, 0, 0],
    ]
    .concat();
    chunk(&mut saida, b"IHDR", &ihdr);
    for (tipo, dados) in extras {
        chunk(&mut saida, tipo, dados);
    }
    chunk(&mut saida, b"IDAT", idat);
    chunk(&mut saida, b"IEND", &[]);
    saida
}

/// Fluxo zlib que expande para `n` zeros: um literal e repetições, em Huffman fixo.
pub fn zlib_zeros(n: usize) -> Vec<u8> {
    let (mut saida, mut acumulado, mut usados) = (vec![0x78, 0x01], 0u32, 0);
    // Os códigos Huffman entram do bit mais alto para o mais baixo; o resto do deflate, ao contrário.
    let mut bits = |valor: u32, quantos: u32| {
        for i in 0..quantos {
            acumulado |= ((valor >> i) & 1) << usados;
            usados += 1;
            if usados == 8 {
                saida.push(acumulado as u8);
                (acumulado, usados) = (0, 0);
            }
        }
    };
    let huffman = |codigo: u32, quantos: u32| codigo.reverse_bits() >> (32 - quantos);
    bits(1, 1); // último bloco
    bits(1, 2); // Huffman fixo
    bits(huffman(0x30, 8), 8); // literal 0
    for _ in 0..(n - 1) / 258 {
        bits(huffman(0xc5, 8), 8); // comprimento 258
        bits(0, 5); // distância 1
    }
    for _ in 0..(n - 1) % 258 {
        bits(huffman(0x30, 8), 8);
    }
    bits(0, 7); // fim do bloco
    bits(0, 7); // completa o último byte
    // Adler-32 de `n` zeros: a soma simples fica em 1, a acumulada vale `n`.
    saida.extend((((n % 65521) as u32) << 16 | 1).to_be_bytes());
    saida
}
