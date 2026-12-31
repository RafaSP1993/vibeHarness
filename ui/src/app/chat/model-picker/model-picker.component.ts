import {
  Component,
  DestroyRef,
  ElementRef,
  computed,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import type { ModelChoice } from '../../generated/ModelChoice';
import type { Section } from '../../generated/Section';
import { LOCAL, providerName } from '../../shared/providers';
import { money } from '../words';

interface Group {
  provider: string;
  models: ModelChoice[];
}

/** The list of models, by provider. The ones that cannot be used say why. */
@Component({
  selector: 'app-model-picker',
  templateUrl: './model-picker.component.html',
  styleUrl: './model-picker.component.scss',
  host: { '(keydown.escape)': 'close()' },
})
export class ModelPickerComponent {
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);

  readonly models = input.required<ModelChoice[]>();
  /** Empty if the one of the conversation is no longer in the list. */
  readonly model = input.required<string>();
  readonly chosen = output<string>();
  /** The list is going to be seen, so it has to be true. */
  readonly listed = output();
  readonly opened = output<Section>();

  protected readonly open = signal(false);
  protected readonly name = computed(() => {
    const model = this.models().find((one) => one.id === this.model());
    return model?.name ?? (this.models().length ? 'El de antes, que ya no está' : 'Sin modelos');
  });
  protected readonly ready = computed(() =>
    byProvider(this.models().filter((one) => one.state === 'ready')),
  );
  protected readonly others = computed(() =>
    byProvider(this.models().filter((one) => one.state !== 'ready')),
  );
  protected readonly providerName = providerName;
  private readonly toggler = viewChild.required<ElementRef<HTMLButtonElement>>('toggler');

  constructor() {
    const outside = (event: Event) => {
      if (!this.host.nativeElement.contains(event.target as Node)) this.open.set(false);
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('focusin', outside);
    inject(DestroyRef).onDestroy(() => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('focusin', outside);
    });
  }

  protected toggle(): void {
    if (!this.open()) this.listed.emit();
    this.open.update((open) => !open);
  }

  protected close(): void {
    if (!this.open()) return;
    this.open.set(false);
    this.toggler().nativeElement.focus();
  }

  /** The arrows of the keyboard choose too, and then the list stays. They have no detail. */
  protected clicked(event: MouseEvent): void {
    if (event.detail > 0) this.close();
  }

  protected names(group: Group): string {
    return group.models.map((one) => one.name).join(', ');
  }

  protected price({ provider, input_price, output_price }: ModelChoice): string {
    if (provider === LOCAL) return 'Gratis';
    return `${money(input_price)} / ${money(output_price)}`;
  }

  protected solve(group: Group): void {
    this.close();
    this.opened.emit(group.models[0].state === 'no_key' ? 'keys' : 'providers');
  }
}

function byProvider(models: ModelChoice[]): Group[] {
  const groups = new Map<string, ModelChoice[]>();
  for (const one of models) groups.set(one.provider, [...(groups.get(one.provider) ?? []), one]);
  return [...groups].map(([provider, all]) => ({ provider, models: all }));
}
