const NAMES: Partial<Record<string, string>> = {
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
  mistral: 'Mistral',
  ollama: 'Ollama',
  openai: 'OpenAI',
};

/** The name that the user knows. */
export function providerName(provider: string): string {
  return NAMES[provider] ?? provider;
}
