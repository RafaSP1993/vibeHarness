import { Component, input } from '@angular/core';

/** The window for approvals and keys. It never shows text from the main window. */
@Component({
  selector: 'app-protected',
  templateUrl: './protected.component.html',
})
export class ProtectedComponent {
  /** Chosen by the core when it creates the window. */
  readonly section = input.required<string>();
}
