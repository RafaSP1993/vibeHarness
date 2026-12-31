import { Component, input } from '@angular/core';
import { ApprovalsComponent } from './approvals/approvals.component';
import { BackupsComponent } from './backups/backups.component';
import { DomainsComponent } from './domains/domains.component';
import { KeysComponent } from './keys/keys.component';
import { LimitsComponent } from './limits/limits.component';
import { ProvidersComponent } from './providers/providers.component';

/** The window for approvals and keys. It never shows text from the main window. */
@Component({
  selector: 'app-protected',
  imports: [
    ApprovalsComponent,
    BackupsComponent,
    DomainsComponent,
    KeysComponent,
    LimitsComponent,
    ProvidersComponent,
  ],
  templateUrl: './protected.component.html',
  styleUrl: './protected.component.scss',
})
export class ProtectedComponent {
  /** Chosen by the core when it creates the window. */
  readonly section = input.required<string>();
}
