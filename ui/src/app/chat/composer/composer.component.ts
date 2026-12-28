import { Component, ElementRef, computed, input, output, signal, viewChild } from '@angular/core';

/** Where the user writes. The text stays until the core accepts it. */
@Component({
  selector: 'app-composer',
  templateUrl: './composer.component.html',
  styleUrl: './composer.component.scss',
})
export class ComposerComponent {
  /** Each conversation keeps its own unsent text. */
  readonly conversation = input.required<string | null>();
  readonly running = input(false);
  /** Says in which conversation the core accepted the text, if it did. */
  readonly send = input.required<(text: string) => Promise<string | null>>();
  readonly stopped = output();

  private readonly box = viewChild.required<ElementRef<HTMLTextAreaElement>>('box');
  private readonly drafts = signal<Partial<Record<string, string>>>({});
  private readonly key = computed(() => this.conversation() ?? '');
  protected readonly text = computed(() => this.drafts()[this.key()] ?? '');
  protected readonly sending = signal(false);

  focus(): void {
    this.box().nativeElement.focus();
  }

  protected stop(): void {
    this.stopped.emit();
    // The button goes away.
    this.focus();
  }

  protected write(text: string): void {
    this.keep(this.key(), text);
  }

  protected press(event: KeyboardEvent): void {
    // An Enter that ends a composed character is not an order to send.
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    if (!event.repeat) void this.submit();
  }

  protected async submit(): Promise<void> {
    const key = this.key();
    const text = this.text();
    if (!text.trim() || this.running() || this.sending()) return;
    this.sending.set(true);
    const accepted = await this.send()(text).catch(() => null);
    this.sending.set(false);
    if (accepted === null) return;
    const draft = this.drafts()[key] ?? '';
    this.keep(key, '');
    // What was written meanwhile goes on in the same conversation, which can be new.
    if (draft !== text) this.keep(accepted, draft);
  }

  private keep(key: string, text: string): void {
    this.drafts.update((drafts) => ({ ...drafts, [key]: text }));
  }
}
