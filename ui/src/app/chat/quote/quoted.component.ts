import { Component, input } from '@angular/core';
import type { Author } from '../../generated/Author';

/** The text of a quote and who wrote it, always as plain text. */
@Component({
  selector: 'app-quoted',
  template: `
    <span class="author">{{ author() === 'user' ? 'Tú' : 'El modelo' }}</span>
    <span class="text" dir="auto" [textContent]="text()"></span>
  `,
  styles: `
    :host {
      display: block;
      padding-left: 0.625rem;
      border-left: 3px solid var(--bs-primary);
      font-size: 0.875rem;
      text-align: left;
    }
    .author {
      display: block;
      font-weight: 600;
    }
    .text {
      display: -webkit-box;
      overflow: hidden;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 3;
      white-space: pre-wrap;
      overflow-wrap: anywhere;
    }
  `,
})
export class QuotedComponent {
  readonly text = input.required<string>();
  readonly author = input.required<Author>();
}
