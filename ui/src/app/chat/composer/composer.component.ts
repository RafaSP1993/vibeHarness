import { Component, ElementRef, computed, input, output, signal, viewChild } from '@angular/core';
import type { QuotePlace } from '../../generated/QuotePlace';
import { Quoted } from '../quote/quote';
import { QuotedComponent } from '../quote/quoted.component';

const MOST_QUOTES = 10;

interface Draft {
  text: string;
  quotes: Quoted[];
  /** What the user has to know about it. */
  note: string;
}
const EMPTY: Draft = { text: '', quotes: [], note: '' };

/** Where the user writes. The text stays until the core accepts it. */
@Component({
  selector: 'app-composer',
  imports: [QuotedComponent],
  templateUrl: './composer.component.html',
  styleUrl: './composer.component.scss',
})
export class ComposerComponent {
  /** Each conversation keeps its own unsent text. */
  readonly conversation = input.required<string | null>();
  readonly running = input(false);
  /** Says in which conversation the core accepted the text, if it did. */
  readonly send = input.required<(text: string, quotes: QuotePlace[]) => Promise<string | null>>();
  readonly stopped = output();

  private readonly box = viewChild.required<ElementRef<HTMLTextAreaElement>>('box');
  private readonly drafts = signal<Partial<Record<string, Draft>>>({});
  private readonly key = computed(() => this.conversation() ?? '');
  protected readonly draft = computed(() => this.drafts()[this.key()] ?? EMPTY);
  protected readonly sending = signal(false);

  focus(): void {
    this.box().nativeElement.focus();
  }

  quote(quoted: Quoted): void {
    const { quotes } = this.draft();
    const full = quotes.length >= MOST_QUOTES;
    if (full) this.keep(this.key(), { note: `Un mensaje puede llevar ${MOST_QUOTES} citas.` });
    else this.keep(this.key(), { quotes: [...quotes, quoted] });
    this.focus();
  }

  /** The text of an edit that came late. */
  takeBack(edited: string): void {
    const { text } = this.draft();
    this.keep(this.key(), {
      text: text.trim() ? `${text}\n\n${edited}` : edited,
      note: 'El mensaje ya se había enviado. Aquí tienes lo que habías cambiado.',
    });
    this.focus();
  }

  protected unquote(quoted: Quoted): void {
    const quotes = this.draft().quotes.filter((one) => one !== quoted);
    this.keep(this.key(), { quotes, note: '' });
    this.focus();
  }

  protected stop(): void {
    this.stopped.emit();
    // The button goes away.
    this.focus();
  }

  protected write(text: string): void {
    this.keep(this.key(), { text });
  }

  protected press(event: KeyboardEvent): void {
    // An Enter that ends a composed character is not an order to send.
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    if (!event.repeat) void this.submit();
  }

  protected async submit(): Promise<void> {
    const key = this.key();
    const { text, quotes } = this.draft();
    if (!text.trim() || this.sending()) return;
    this.sending.set(true);
    const places = quotes.map((one) => one.place);
    const accepted = await this.send()(text, places).catch(() => null);
    this.sending.set(false);
    if (accepted === null) return;
    const now = this.drafts()[key] ?? EMPTY;
    this.keep(key, EMPTY);
    // What was written meanwhile goes on in the same conversation, which can be new.
    const rest = now.quotes.filter((one) => !quotes.includes(one));
    if (now.text !== text) this.keep(accepted, { text: now.text });
    if (rest.length) this.keep(accepted, { quotes: rest });
  }

  private keep(key: string, change: Partial<Draft>): void {
    this.drafts.update((drafts) => ({
      ...drafts,
      [key]: { ...(drafts[key] ?? EMPTY), ...change },
    }));
  }
}
