export type AssistantSettings = {
  baseUrl: string;
  model: string;
  apiKeyEnv: string;
  allowedRoots: string[];
};

export type AssistedPreviewLine = {
  accountCode: string;
  accountName: string;
  side: "debit" | "credit";
  amountMinor: number;
  memo?: string | null;
  taxCodeId?: string | null;
};

export type AssistedPreview = {
  token: string;
  bookId: string;
  entries: {
    sourceId: string;
    transactionDate: string;
    description: string;
    lines: AssistedPreviewLine[];
    attachmentPaths: string[];
    questions: string[];
  }[];
  links: { sourceId: string; entryId: string; description: string; attachmentPaths: string[] }[];
  warnings: string[];
};

export type AssistedImportResult = { entryIds: string[]; attachmentCount: number; reused: boolean };
export type AssistedGeneration = { content: string; message: string; toolsUsed: string[] };
export type AssistantBridgeStatus = { running: boolean; connectionFile: string | null; executablePath: string; args?: string[] };
