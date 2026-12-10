// Zustand der Vorschau-Werkzeuge (z. B. welcher Clip gerade zugeschnitten wird).
export const preview = $state<{ cropClip: string | null }>({ cropClip: null });
