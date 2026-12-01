// What the specs keep on `window` for their checks inside the page.
export {}

declare global {
  interface Frame {
    present: boolean
    top: number
    height: number
    opacity: number
    animations: { property: string; duration: number; easing: string }[]
  }

  interface LayoutShift extends PerformanceEntry {
    value: number
  }

  interface Window {
    reportCspViolation: (text: string) => void
    motionFrames: Frame[]
    motionDone: boolean
    documentSeen: Set<string>
    documentDone: boolean
    shifted: number
    backgrounds: string[]
    transitions: number
    underBar?: string | null
    skeleton?: number
    bars: number
  }
}
