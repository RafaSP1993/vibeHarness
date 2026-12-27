import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import type { AppError } from '../generated/AppError';
import type { AppStatus } from '../generated/AppStatus';

const EXPLANATIONS: Partial<Record<string, string>> = {
  database_too_new:
    'Una versión más nueva de la app creó los datos. Instala la última versión para abrirlos.',
  database_damaged: 'La base de datos está dañada. No se ha borrado ni cambiado nada.',
  database_unavailable: 'No se puede usar la base de datos. Cierra la app y vuelve a abrirla.',
};

function isAppError(error: unknown): error is AppError {
  return typeof error === 'object' && error !== null && 'code' in error && 'message' in error;
}

@Component({
  selector: 'app-status',
  templateUrl: './status.component.html',
})
export class StatusComponent {
  private readonly core = inject(CoreService);

  protected readonly status = signal<AppStatus | null>(null);
  protected readonly problem = signal<{ explanation: string; detail: string } | null>(null);

  constructor() {
    void this.load();
  }

  private async load(): Promise<void> {
    try {
      this.status.set(await this.core.appStatus());
    } catch (error) {
      const known = isAppError(error) ? EXPLANATIONS[error.code] : undefined;
      this.problem.set({
        explanation: known ?? 'Ha ocurrido un error inesperado.',
        detail: isAppError(error) ? error.message : String(error),
      });
    }
  }
}
