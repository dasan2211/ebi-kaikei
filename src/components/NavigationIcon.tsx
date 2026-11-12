import { BookOpen, Bot, Calculator, House, ListTree, NotebookPen, Paperclip, Scale, Settings2, SquarePen, type LucideIcon } from "lucide-react";
import type { PageId } from "./AppShell";

const icons: Record<PageId, LucideIcon> = {
  dashboard: House,
  journal: SquarePen,
  assistant: Bot,
  "journal-book": NotebookPen,
  ledger: BookOpen,
  "trial-balance": Scale,
  closing: Calculator,
  attachments: Paperclip,
  accounts: ListTree,
  settings: Settings2
};

export function NavigationIcon({ page }: { page: PageId }) {
  const Icon = icons[page];
  return <Icon className="navigation-icon" size={18} strokeWidth={1.8} aria-hidden="true" focusable="false" />;
}
