const NAMES: Partial<Record<string, string>> = {
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
  mistral: 'Mistral',
  ollama: 'Ollama',
  openai: 'OpenAI',
};

/** In the order of the lists. */
export const PROVIDERS = Object.keys(NAMES);

/** Its models run on this computer. */
export const LOCAL = 'ollama';

/** The name that the user knows. */
export function providerName(provider: string): string {
  return NAMES[provider] ?? provider;
}
