use crate::selectors::{compose_window, list, prelude, sel};

pub const SHOWN_TEXT_JS: &str = r#"
const shownText = (node) => {
  if (node.nodeType === Node.TEXT_NODE) return node.data;
  if (node.nodeName === 'IMG') return /\p{Emoji}/u.test(node.alt) ? node.alt : '';
  if (node.nodeName === 'BR') return '\n';
  if (node.nodeType !== Node.ELEMENT_NODE) return '';
  const text = node.querySelector('img') ? [...node.childNodes].map(shownText).join('') : node.innerText || '';
  return getComputedStyle(node).display.startsWith('inline') ? text : `\n${text}\n`;
};
"#;

pub fn reply_field_js() -> String {
    format!(
        r#"(() => {{ {prelude} {window} {SHOWN_TEXT_JS}
const isField = (el) => el.isContentEditable && !el.parentElement?.isContentEditable && visible(el);
const fields = [...(composeWindow || document).querySelectorAll({composer}.join(','))].filter(isField);
return fields.length ? fields.map(shownText).join('\n') : null;
}})()"#,
        prelude = prelude(),
        window = compose_window(),
        composer = list(&sel::COMPOSER),
    )
}
