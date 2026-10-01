import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AccountsPage } from "./AccountsPage";

const mocks=vi.hoisted(()=>({list:vi.fn(),save:vi.fn()}));
vi.mock("../lib/tauri",()=>({listAccounts:mocks.list,listAccountsForManagement:mocks.list,saveAccount:mocks.save}));
vi.mock("../i18n/context",()=>({useI18n:()=>({t:(key:string)=>key})}));
const accounts=[{id:"account-cash",code:"1000",name:"Cash",accountType:"asset",normalSide:"debit",isActive:true},{id:"custom",code:"6100",name:"Travel",accountType:"expense",normalSide:"debit",isActive:false}];
beforeEach(()=>{mocks.list.mockReset().mockResolvedValue(accounts);mocks.save.mockReset().mockResolvedValue("new-account");});

describe("account management",()=>{
  it("searches accounts including inactive ones",async()=>{
    const user=userEvent.setup();render(<AccountsPage bookId="book-1"/>);
    expect(await screen.findByText("Travel")).toBeInTheDocument();
    await user.type(screen.getByRole("textbox",{name:"accounts.search_label"}),"Travel");
    expect(screen.queryByText("Cash")).not.toBeInTheDocument();
    expect(screen.getByText("Travel")).toBeInTheDocument();
  });
  it("creates an account and reloads the management list",async()=>{
    const user=userEvent.setup();render(<AccountsPage bookId="book-1"/>);
    await user.click(screen.getByRole("button",{name:/accounts.add/}));
    await user.type(screen.getByRole("textbox",{name:"accounts.columns.code"}),"9900");
    await user.type(screen.getByRole("textbox",{name:"accounts.columns.name"}),"Supplies");
    await user.click(screen.getByRole("button",{name:"accounts.save"}));
    await waitFor(()=>expect(mocks.save).toHaveBeenCalledWith("book-1",expect.objectContaining({code:"9900",name:"Supplies",isActive:true})));
    expect(mocks.list).toHaveBeenCalledTimes(2);
  });
});
