/** A space where Han text meets a value that starts with a Latin letter or digit ("開啟 dev", "開啟開發叢集"). */
export const latinStart = (text: string) => (/^[A-Za-z0-9]/.test(text) ? " " : "")
