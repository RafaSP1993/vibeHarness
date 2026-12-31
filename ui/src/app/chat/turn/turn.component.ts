import { NgTemplateOutlet } from '@angular/common';
import { Component, computed, input, output } from '@angular/core';
import type { Section } from '../../generated/Section';
import { SafeTextComponent } from '../../shared/safe-text/safe-text.component';
import type { Turn } from '../turns';
import { QuotedComponent } from '../quote/quoted.component';
import { UsageComponent } from '../usage/usage.component';
import { endingOf } from '../words';

/** A question, its reply, and how it ended. */
@Component({
  selector: 'app-turn',
  imports: [NgTemplateOutlet, QuotedComponent, SafeTextComponent, UsageComponent],
  templateUrl: './turn.component.html',
  styleUrl: './turn.component.scss',
})
export class TurnComponent {
  readonly turn = input.required<Turn>();
  /** Only the last one can be asked again. */
  readonly last = input(false);
  /** It is the first one with new instructions. */
  readonly instructed = input(false);
  /** What it waits for before another attempt. */
  readonly waiting = input<string | null>(null);
  readonly retried = output<string>();
  readonly opened = output<Section>();
  /** The message that a quote comes from. */
  readonly sourceAsked = output<string>();

  protected readonly screens: Partial<Record<Section, string>> = {
    keys: 'Abrir las claves',
    limits: 'Abrir los límites',
    providers: 'Abrir los proveedores',
  };
  protected readonly ending = computed(() => endingOf(this.turn()));
  protected readonly retryable = computed(
    () => this.last() && !['running', 'completed'].includes(this.turn().status),
  );
  protected readonly empty = computed(
    () => !this.turn().reply?.parts.some((part) => part.text || part.kind === 'unknown'),
  );
}
