import { type Token, type Tokens, marked } from 'marked';

/** The only things that the text of a model can become. */
export type Piece =
  | { kind: 'text' | 'code' | 'codeblock'; text: string }
  | { kind: 'break' | 'rule' }
  | { kind: 'paragraph' | 'plain' | 'quote' | 'strong' | 'em' | 'del'; pieces: Piece[] }
  | { kind: 'heading'; level: number; pieces: Piece[] }
  | { kind: 'link'; url: string; host: string; pieces: Piece[] }
  | { kind: 'list'; start: number | null; items: Piece[][] }
  | { kind: 'table'; header: Piece[][]; rows: Piece[][][] };

const MAX_LENGTH = 1_000_000;
const MAX_DEPTH = 20;
const MAX_PIECES = 20_000;
/** Nested lists this deep take too long to read. */
const DEEP_LIST = /^[ \t]{80,}(?:[-*+]|\d+[.)])[ \t]/m;

class TooComplex extends Error {}

/** Reads Markdown. Text beyond the limits stays as it was written. */
export function toPieces(text: string): Piece[] {
  if (text.length > MAX_LENGTH || DEEP_LIST.test(text)) return [{ kind: 'text', text }];
  try {
    return new Reader().read(marked.lexer(text, { gfm: true }), 1);
  } catch (error) {
    // `marked` runs out of stack with enough nesting.
    if (error instanceof TooComplex || error instanceof RangeError) return [{ kind: 'text', text }];
    throw error;
  }
}

class Reader {
  private count = 0;

  read(tokens: Token[] | undefined, depth: number): Piece[] {
    // An empty cell or list item counts too.
    if (depth > MAX_DEPTH || ++this.count > MAX_PIECES) throw new TooComplex();
    const pieces: Piece[] = [];
    for (const token of tokens ?? []) {
      if (++this.count > MAX_PIECES) throw new TooComplex();
      const piece = this.one(token as Tokens.Generic, depth + 1);
      if (piece) pieces.push(piece);
    }
    return pieces;
  }

  private one(token: Tokens.Generic, depth: number): Piece | null {
    const inside = () => this.read(token.tokens, depth);
    switch (token.type) {
      case 'space':
      case 'def':
        return null;
      case 'text':
        // Inside a list, a text holds other pieces.
        if (token.tokens) return { kind: 'plain', pieces: inside() };
        return { kind: 'text', text: decode(String(token['text'])) };
      case 'escape':
        return { kind: 'text', text: String(token['text']) };
      case 'codespan':
        return { kind: 'code', text: String(token['text']) };
      case 'code':
        return { kind: 'codeblock', text: String(token['text']) };
      case 'br':
        return { kind: 'break' };
      case 'hr':
        return { kind: 'rule' };
      case 'paragraph':
      case 'strong':
      case 'em':
      case 'del':
        return { kind: token.type, pieces: inside() };
      case 'blockquote':
        return { kind: 'quote', pieces: inside() };
      case 'heading':
        // The screen already uses the first two levels.
        return {
          kind: 'heading',
          level: Math.min(Number(token['depth']) + 2, 6),
          pieces: inside(),
        };
      case 'checkbox':
        return { kind: 'text', text: token['checked'] ? '☑ ' : '☐ ' };
      case 'link': {
        const url = webAddress(String(token['href']));
        if (!url) return { kind: 'text', text: token.raw };
        return { kind: 'link', url: url.href, host: url.host, pieces: inside() };
      }
      case 'image':
        return {
          kind: 'text',
          text: `Imagen: ${String(token['text'])} (${String(token['href'])})`,
        };
      case 'list': {
        const { items, ordered, start } = token as Tokens.List;
        return {
          kind: 'list',
          start: ordered ? Number(start) : null,
          items: items.map((item) => this.read(item.tokens, depth)),
        };
      }
      case 'table': {
        const { header, rows } = token as Tokens.Table;
        const row = (cells: Tokens.TableCell[]) =>
          cells.map((cell) => this.read(cell.tokens, depth));
        return { kind: 'table', header: row(header), rows: rows.map(row) };
      }
      default:
        // HTML, and anything that a new version of `marked` could add.
        return { kind: 'text', text: token.raw };
    }
  }
}

/** Only complete web addresses, and without a user, which can look like a host. */
function webAddress(text: string): URL | null {
  const url = URL.parse(text);
  const web = url && /^https?:$/.test(url.protocol) && !url.username && !url.password;
  return web ? url : null;
}

const ENTITIES: Partial<Record<string, string>> = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: '\u00A0',
};

/** The result is only ever shown as text, so it needs no care with HTML. */
function decode(text: string): string {
  return text.replace(/&(?:#(\d{1,7})|#x([\da-f]{1,6})|([a-z]{2,4}));/gi, (raw, dec, hex, name) => {
    if (name) return ENTITIES[String(name)] ?? raw;
    const code = dec ? Number(dec) : parseInt(String(hex), 16);
    return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : raw;
  });
}
