import { Component, computed, input } from '@angular/core';

export interface Part {
  text: string;
  /** The text is the code of a character that would not be seen. */
  code: boolean;
}

/** Control, format, unassigned, private and lone surrogate characters, and unusual spaces. */
const HIDDEN = /(?![\n\t ])[\p{C}\p{Z}\p{Default_Ignorable_Code_Point}\u2800]/u;

/** Separates what can be read from what hides or reorders text. */
export function reveal(text: string): Part[] {
  const parts: Part[] = [];
  let seen = '';
  for (const character of text) {
    if (!HIDDEN.test(character)) {
      seen += character;
      continue;
    }
    if (seen) parts.push({ text: seen, code: false });
    seen = '';
    const code = character.codePointAt(0) ?? 0;
    parts.push({ text: `U+${code.toString(16).toUpperCase().padStart(4, '0')}`, code: true });
  }
  if (seen) parts.push({ text: seen, code: false });
  return parts;
}

/** Shows text whole, with its hidden characters as codes. */
@Component({
  selector: 'app-reveal',
  // Bound, because spaces of the template would look like part of the text.
  template: `
    @for (part of parts(); track $index) {
      @if (part.code) {
        <mark [textContent]="part.text"></mark>
      } @else {
        <span [textContent]="part.text"></span>
      }
    }
  `,
})
export class RevealComponent {
  readonly text = input.required<string>();
  protected readonly parts = computed(() => reveal(this.text()));
}
