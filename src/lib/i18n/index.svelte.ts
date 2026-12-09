// Minimale Übersetzung: Schlüssel → Text. Fehlende Schlüssel fallen auf Deutsch zurück,
// dann auf den Schlüssel selbst (fällt beim Testen sofort auf).
import de from './de.json';
import en from './en.json';

export type Locale = 'de' | 'en';
type Messages = Record<string, string>;

const messages: Record<Locale, Messages> = { de, en };
const STORAGE_KEY = 'locale';

function initialLocale(): Locale {
  const saved = localStorage.getItem(STORAGE_KEY);
  if (saved === 'de' || saved === 'en') return saved;
  return navigator.language.toLowerCase().startsWith('de') ? 'de' : 'en';
}

export const i18n = $state({ locale: initialLocale() });

export function setLocale(locale: Locale) {
  i18n.locale = locale;
  localStorage.setItem(STORAGE_KEY, locale);
  document.documentElement.lang = locale;
}

export function t(key: string): string {
  return messages[i18n.locale][key] ?? messages.de[key] ?? key;
}
