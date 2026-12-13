const en = {
  loading: "Loading …",
  unreachable: "The management does not answer. Is 3lisx admin running?",
  retry: "Try again",

  logIn: "Log in",
  logOut: "Log out",
  name: "Name",
  password: "Password",
  wrongCredentials: "Name or password is wrong.",
  tooManyAttempts: "Too many wrong passwords. Try again in 15 minutes.",
  firstUser: "Users are created on the server:",

  navigation: "Pages",
  overview: "Overview",
  version: "Version",
  started: "Running since",
  activeConfiguration: "Active configuration",
  refresh: "Refresh",

  changePassword: "Change password",
  currentPassword: "Current password",
  newPassword: "New password",
  repeatPassword: "Repeat new password",
  passwordRules: "At least 12 characters. All your sessions will end.",
  passwordsDiffer: "The new passwords are not the same.",
  wrongPassword: "The current password is wrong.",
  passwordChanged: "The password has been changed. Log in with the new one.",

  roles: {
    "read-only": "read only",
    operator: "operator",
    administrator: "administrator",
  },
};

const de: typeof en = {
  loading: "Wird geladen …",
  unreachable: "Die Verwaltung antwortet nicht. Läuft 3lisx admin?",
  retry: "Erneut versuchen",

  logIn: "Anmelden",
  logOut: "Abmelden",
  name: "Name",
  password: "Passwort",
  wrongCredentials: "Name oder Passwort ist falsch.",
  tooManyAttempts: "Zu viele falsche Passwörter. Bitte in 15 Minuten erneut versuchen.",
  firstUser: "Benutzer werden auf dem Server angelegt:",

  navigation: "Seiten",
  overview: "Übersicht",
  version: "Version",
  started: "Läuft seit",
  activeConfiguration: "Aktive Konfiguration",
  refresh: "Aktualisieren",

  changePassword: "Passwort ändern",
  currentPassword: "Aktuelles Passwort",
  newPassword: "Neues Passwort",
  repeatPassword: "Neues Passwort wiederholen",
  passwordRules: "Mindestens 12 Zeichen. Alle deine Sitzungen werden beendet.",
  passwordsDiffer: "Die neuen Passwörter stimmen nicht überein.",
  wrongPassword: "Das aktuelle Passwort ist falsch.",
  passwordChanged: "Das Passwort wurde geändert. Melde dich mit dem neuen an.",

  roles: {
    "read-only": "nur lesen",
    operator: "Betrieb",
    administrator: "Administration",
  },
};

export const language = navigator.language.startsWith("de") ? "de" : "en";
export const texts = language === "de" ? de : en;
