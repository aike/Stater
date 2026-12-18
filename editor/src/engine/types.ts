export type LogLevel = "info" | "error";

export interface LogMessage {
  level: LogLevel;
  text: string;
}
