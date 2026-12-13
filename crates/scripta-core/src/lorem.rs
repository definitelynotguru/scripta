//! Lorem generation helpers over the faker-js verbatim latin corpus.

use crate::lorem_words::LOREM_WORDS;

fn word_at(seed: u64) -> &'static str {
    LOREM_WORDS[(seed % LOREM_WORDS.len() as u64) as usize]
}

fn advance(seed: u64, step: u64) -> u64 {
    seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(step.max(1)) | 1
}

pub fn random_word(seed: u64) -> String {
    word_at(seed).to_string()
}

pub fn random_sentence(seed: u64, words: usize) -> String {
    let mut state = seed | 1;
    let mut parts = Vec::new();
    for index in 0..words.max(1) {
        state = advance(state, index as u64 + 1);
        parts.push(word_at(state));
    }
    let mut sentence = parts.join(" ");
    if let Some(first) = sentence.get(..1) {
        sentence = first.to_uppercase() + &sentence[1..];
    }
    sentence.push('.');
    sentence
}

pub fn random_paragraph(seed: u64, sentences: usize) -> String {
    let mut state = seed | 1;
    let mut parts = Vec::new();
    for index in 0..sentences.max(1) {
        state = advance(state, index as u64 + 7);
        let words = 4 + (state % 6) as usize;
        parts.push(random_sentence(state, words));
    }
    parts.join(" ")
}
