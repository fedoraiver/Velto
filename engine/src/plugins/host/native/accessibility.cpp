// A read-only, exact AutomationId lookup rooted at the approved worker frame.
// Do not search the desktop or fall back to text, coordinates or a nearby control.
#include "editor.h"
#include <UIAutomation.h>
#include <wrl/client.h>
#include <cmath>
#include <thread>

namespace {
using Microsoft::WRL::ComPtr;

bool owned(HWND frame) {
    DWORD process = 0;
    return frame && IsWindowVisible(frame) && GetWindowThreadProcessId(frame, &process)
        && process == GetCurrentProcessId();
}

bool read(HWND frame, const wchar_t* id, double minimum, double maximum, double& result) {
    ComPtr<IUIAutomation> client;
    if (!owned(frame) || FAILED(CoCreateInstance(__uuidof(CUIAutomation), nullptr,
            CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&client)))) return false;
    ComPtr<IUIAutomationElement> root;
    if (FAILED(client->ElementFromHandle(frame, &root)) || !root) return false;

    VARIANT key{};
    key.vt = VT_BSTR;
    key.bstrVal = SysAllocString(id);
    if (!key.bstrVal) return false;
    ComPtr<IUIAutomationCondition> condition;
    const auto created = client->CreatePropertyCondition(UIA_AutomationIdPropertyId, key, &condition);
    VariantClear(&key);
    if (FAILED(created) || !condition) return false;

    ComPtr<IUIAutomationElementArray> elements;
    int count = 0;
    if (FAILED(root->FindAll(TreeScope_Descendants, condition.Get(), &elements)) || !elements
        || FAILED(elements->get_Length(&count)) || count != 1) return false;
    ComPtr<IUIAutomationElement> item;
    if (FAILED(elements->GetElement(0, &item)) || !item) return false;
    int process = 0;
    BOOL password = TRUE, hidden = TRUE, enabled = FALSE;
    UIA_HWND handle{};
    if (FAILED(item->get_CurrentNativeWindowHandle(&handle))) return false;
    const auto child = static_cast<HWND>(handle);
    if (FAILED(item->get_CurrentProcessId(&process)) || DWORD(process) != GetCurrentProcessId()
        || (child && child != frame && (!IsChild(frame, child) || !owned(child)))
        || FAILED(item->get_CurrentIsPassword(&password)) || password
        || FAILED(item->get_CurrentIsOffscreen(&hidden)) || hidden
        || FAILED(item->get_CurrentIsEnabled(&enabled)) || !enabled) return false;

    ComPtr<IUIAutomationRangeValuePattern> range;
    double low = 0, high = 0, current = 0;
    if (FAILED(item->GetCurrentPatternAs(UIA_RangeValuePatternId, IID_PPV_ARGS(&range))) || !range
        || FAILED(range->get_CurrentMinimum(&low)) || low != minimum
        || FAILED(range->get_CurrentMaximum(&high)) || high != maximum
        || FAILED(range->get_CurrentValue(&current)) || !std::isfinite(current)
        || current < low || current > high || !owned(frame)) return false;
    result = current;
    return true;
}
}

bool Editor::readRange(const wchar_t* id, double minimum, double maximum, double& value) const {
    const HWND frame = hwnd;
    if (!attached || !owned(frame) || !*id || !std::isfinite(minimum)
        || !std::isfinite(maximum) || minimum >= maximum) return false;

    // UI Automation requires a dedicated MTA thread for our own windows. Keep
    // synchronous provider messages flowing without dequeuing input or timers.
    // The supervisor's control deadline covers the entire operation.
    bool ok = false;
    std::thread reader([&] {
        if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED))) return;
        try { ok = read(frame, id, minimum, maximum, value); }
        catch (...) { ok = false; }
        CoUninitialize();
    });
    HANDLE thread = reader.native_handle();
    while (MsgWaitForMultipleObjects(1, &thread, FALSE, INFINITE, QS_SENDMESSAGE) == WAIT_OBJECT_0 + 1) {
        MSG msg{};
        PeekMessageW(&msg, nullptr, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
    }
    reader.join();
    return ok && attached && hwnd == frame && owned(frame);
}
