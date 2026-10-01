import { render, screen, waitFor, within } from "@testing-library/react";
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

  it("edits a custom account's structure, parent, and active status", async () => {
    const user = userEvent.setup();
    render(<AccountsPage bookId="book-1" />);
    const row = (await screen.findByText("Travel")).closest("tr");
    expect(row).not.toBeNull();
    await user.click(within(row as HTMLElement).getByRole("button", { name: "accounts.edit" }));

    await user.clear(screen.getByRole("textbox", { name: "accounts.columns.code" }));
    await user.type(screen.getByRole("textbox", { name: "accounts.columns.code" }), "6110");
    await user.clear(screen.getByRole("textbox", { name: "accounts.columns.name" }));
    await user.type(screen.getByRole("textbox", { name: "accounts.columns.name" }), "Client travel");
    await user.selectOptions(screen.getByRole("combobox", { name: "accounts.columns.type" }), "liability");
    await user.selectOptions(screen.getByRole("combobox", { name: "accounts.columns.normal_side" }), "credit");
    await user.selectOptions(screen.getByRole("combobox", { name: "accounts.parent" }), "account-cash");
    await user.click(screen.getByRole("checkbox", { name: "accounts.status.active" }));
    await user.click(screen.getByRole("button", { name: "accounts.save" }));

    await waitFor(() => expect(mocks.save).toHaveBeenCalledWith("book-1", {
      id: "custom",
      code: "6110",
      name: "Client travel",
      accountType: "liability",
      normalSide: "credit",
      parentId: "account-cash",
      isActive: true
    }));
    expect(await screen.findByText("accounts.saved")).toBeInTheDocument();
    expect(mocks.list).toHaveBeenCalledTimes(2);
  });

  it("keeps edited values after a save rejection and allows a retry", async () => {
    mocks.save.mockRejectedValueOnce(new Error("account code already exists"));
    const user = userEvent.setup();
    render(<AccountsPage bookId="book-1" />);
    await screen.findByText("Travel");
    await user.click(screen.getByRole("button", { name: /accounts.add/ }));
    await user.type(screen.getByRole("textbox", { name: "accounts.columns.code" }), "9900");
    await user.type(screen.getByRole("textbox", { name: "accounts.columns.name" }), "Supplies");
    await user.click(screen.getByRole("button", { name: "accounts.save" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("accounts.load_error");
    expect(screen.getByRole("textbox", { name: "accounts.columns.code" })).toHaveValue("9900");
    expect(screen.getByRole("textbox", { name: "accounts.columns.name" })).toHaveValue("Supplies");
    expect(screen.getByRole("button", { name: "accounts.save" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "accounts.save" }));
    expect(await screen.findByText("accounts.saved")).toBeInTheDocument();
    expect(mocks.save).toHaveBeenCalledTimes(2);
  });

  it("clears a successfully created form if reloading the list fails", async () => {
    mocks.list.mockReset().mockResolvedValueOnce(accounts).mockRejectedValueOnce(new Error("list unavailable"));
    const user = userEvent.setup();
    render(<AccountsPage bookId="book-1" />);
    await screen.findByText("Travel");
    await user.click(screen.getByRole("button", { name: /accounts.add/ }));
    await user.type(screen.getByRole("textbox", { name: "accounts.columns.code" }), "9900");
    await user.type(screen.getByRole("textbox", { name: "accounts.columns.name" }), "Supplies");
    await user.click(screen.getByRole("button", { name: "accounts.save" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("accounts.load_error");
    expect(await screen.findByText("accounts.saved")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "accounts.columns.code" })).not.toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "accounts.columns.name" })).not.toBeInTheDocument();
    expect(mocks.save).toHaveBeenCalledTimes(1);
  });
});
