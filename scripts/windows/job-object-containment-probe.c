// Standalone Windows Job Object qualification probe.
//
// Build from an x64 Visual Studio developer prompt:
//   cl /nologo /W4 /WX job-object-containment-probe.c
// This is test-only and creates/terminates only its own helper processes.
#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

typedef struct ProbeEvents {
    HANDLE ownerReady;
    HANDLE childReady;
    HANDLE descendantReady;
    HANDLE allowMutation;
    HANDLE childBreakawaySucceeded;
} ProbeEvents;

static void fail(const char *api, DWORD error) {
    fprintf(stderr, "%s failed; GetLastError=%lu\n", api, (unsigned long)error);
    ExitProcess(100);
}

static HANDLE open_event(const wchar_t *name) {
    HANDLE handle = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, name);
    if (handle == NULL) fail("OpenEventW", GetLastError());
    return handle;
}

static void set_event(HANDLE event, const char *api) {
    if (!SetEvent(event)) fail(api, GetLastError());
}

static ProbeEvents open_events(wchar_t **names) {
    ProbeEvents e;
    e.ownerReady = open_event(names[0]);
    e.childReady = open_event(names[1]);
    e.descendantReady = open_event(names[2]);
    e.allowMutation = open_event(names[3]);
    e.childBreakawaySucceeded = open_event(names[4]);
    return e;
}

static void close_events(ProbeEvents e) {
    CloseHandle(e.ownerReady);
    CloseHandle(e.childReady);
    CloseHandle(e.descendantReady);
    CloseHandle(e.allowMutation);
    CloseHandle(e.childBreakawaySucceeded);
}

static BOOL wait_event(HANDLE event, DWORD timeout, const char *name) {
    DWORD result = WaitForSingleObject(event, timeout);
    if (result == WAIT_OBJECT_0) return TRUE;
    if (result == WAIT_TIMEOUT) return FALSE;
    fail(name, GetLastError());
    return FALSE;
}

static BOOL spawn_self(
    const wchar_t *commandLine,
    DWORD flags,
    PROCESS_INFORMATION *process) {
    STARTUPINFOW startup = {0};
    startup.cb = sizeof(startup);
    return CreateProcessW(
        NULL, (LPWSTR)commandLine, NULL, NULL, FALSE, flags,
        NULL, NULL, &startup, process);
}

static BOOL spawn_self_with_job_list(
    const wchar_t *commandLine,
    HANDLE job,
    PROCESS_INFORMATION *process) {
    SIZE_T bytes = 0;
    SetLastError(ERROR_SUCCESS);
    InitializeProcThreadAttributeList(NULL, 1, 0, &bytes);
    if (GetLastError() != ERROR_INSUFFICIENT_BUFFER || bytes == 0) return FALSE;
    LPPROC_THREAD_ATTRIBUTE_LIST attributes =
        (LPPROC_THREAD_ATTRIBUTE_LIST)HeapAlloc(GetProcessHeap(), 0, bytes);
    if (attributes == NULL) {
        SetLastError(ERROR_NOT_ENOUGH_MEMORY);
        return FALSE;
    }
    if (!InitializeProcThreadAttributeList(attributes, 1, 0, &bytes)) {
        DWORD error = GetLastError();
        HeapFree(GetProcessHeap(), 0, attributes);
        SetLastError(error);
        return FALSE;
    }
    BOOL ok = UpdateProcThreadAttribute(
        attributes, 0, PROC_THREAD_ATTRIBUTE_JOB_LIST,
        &job, sizeof(job), NULL, NULL);
    DWORD error = ok ? ERROR_SUCCESS : GetLastError();
    STARTUPINFOEXW startup = {0};
    startup.StartupInfo.cb = sizeof(startup);
    startup.lpAttributeList = attributes;
    if (ok) {
        ok = CreateProcessW(
            NULL, (LPWSTR)commandLine, NULL, NULL, FALSE,
            EXTENDED_STARTUPINFO_PRESENT, NULL, NULL,
            &startup.StartupInfo, process);
        error = ok ? ERROR_SUCCESS : GetLastError();
    }
    DeleteProcThreadAttributeList(attributes);
    HeapFree(GetProcessHeap(), 0, attributes);
    SetLastError(error);
    return ok;
}

static void write_pid(const wchar_t *path, DWORD pid) {
    HANDLE file = CreateFileW(path, GENERIC_WRITE, FILE_SHARE_READ, NULL,
                              CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) fail("CreateFileW(pid)", GetLastError());
    char text[32];
    int length = _snprintf_s(text, sizeof(text), _TRUNCATE, "%lu\n",
                             (unsigned long)pid);
    DWORD written = 0;
    if (length < 0 || !WriteFile(file, text, (DWORD)length, &written, NULL) ||
        written != (DWORD)length)
        fail("WriteFile(pid)", GetLastError());
    CloseHandle(file);
}

static void write_marker(const wchar_t *path) {
    HANDLE file = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS,
                              FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) fail("CreateFileW(late marker)", GetLastError());
    static const char marker[] = "unexpected post-owner mutation\n";
    DWORD written = 0;
    if (!WriteFile(file, marker, (DWORD)(sizeof(marker) - 1), &written, NULL) ||
        written != sizeof(marker) - 1)
        fail("WriteFile(late marker)", GetLastError());
    CloseHandle(file);
}

static DWORD read_pid(const wchar_t *path) {
    char text[32] = {0};
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (file == INVALID_HANDLE_VALUE) fail("CreateFileW(read pid)", GetLastError());
    DWORD read = 0;
    if (!ReadFile(file, text, sizeof(text) - 1, &read, NULL))
        fail("ReadFile(pid)", GetLastError());
    CloseHandle(file);
    return (DWORD)strtoul(text, NULL, 10);
}

static int descendant_mode(wchar_t **names, const wchar_t *pidPath) {
    ProbeEvents e = open_events(names);
    BOOL inJob = FALSE;
    if (!IsProcessInJob(GetCurrentProcess(), NULL, &inJob) || !inJob)
        fail("IsProcessInJob(descendant)", GetLastError());
    write_pid(pidPath, GetCurrentProcessId());
    set_event(e.descendantReady, "SetEvent(descendantReady)");
    if (wait_event(e.allowMutation, INFINITE, "WaitForSingleObject(allowMutation)"))
        write_marker(L"mvx-job-probe-descendant-late-mutation.marker");
    close_events(e);
    return 0;
}

static int child_mode(
    wchar_t **names, const wchar_t *exe,
    const wchar_t *childPidPath, const wchar_t *descendantPidPath) {
    ProbeEvents e = open_events(names);
    BOOL inJob = FALSE;
    if (!IsProcessInJob(GetCurrentProcess(), NULL, &inJob) || !inJob)
        fail("IsProcessInJob(child)", GetLastError());
    wchar_t commandLine[4096];
    PROCESS_INFORMATION descendant = {0};
    _snwprintf_s(commandLine, _countof(commandLine), _TRUNCATE,
                 L"\"%s\" --descendant \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\"",
                 exe, names[0], names[1], names[2], names[3], names[4],
                 descendantPidPath);
    if (!spawn_self(commandLine, CREATE_SUSPENDED, &descendant))
        fail("CreateProcessW(descendant)", GetLastError());
    if (ResumeThread(descendant.hThread) == (DWORD)-1)
        fail("ResumeThread(descendant)", GetLastError());
    CloseHandle(descendant.hThread);
    CloseHandle(descendant.hProcess);
    write_pid(childPidPath, GetCurrentProcessId());
    if (!wait_event(e.descendantReady, 20000, "WaitForSingleObject(descendantReady)"))
        fail("descendant-ready timeout", ERROR_TIMEOUT);

    // No BREAKAWAY limit is configured. This explicit attempt must fail.
    PROCESS_INFORMATION escape = {0};
    wchar_t escapeCommand[4096];
    _snwprintf_s(escapeCommand, _countof(escapeCommand), _TRUNCATE,
                 L"\"%s\" --descendant \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\"",
                 exe, names[0], names[1], names[2], names[3], names[4], L"unused.pid");
    if (spawn_self(escapeCommand, CREATE_BREAKAWAY_FROM_JOB, &escape)) {
        TerminateProcess(escape.hProcess, 77);
        CloseHandle(escape.hThread);
        CloseHandle(escape.hProcess);
        set_event(e.childBreakawaySucceeded, "SetEvent(unexpected breakaway)");
    } else {
        DWORD breakawayError = GetLastError();
        if (breakawayError != ERROR_ACCESS_DENIED)
            fail("CreateProcessW(CREATE_BREAKAWAY_FROM_JOB)", breakawayError);
    }
    set_event(e.childReady, "SetEvent(childReady)");
    if (wait_event(e.allowMutation, INFINITE, "WaitForSingleObject(allowMutation)"))
        write_marker(L"mvx-job-probe-child-late-mutation.marker");
    close_events(e);
    return 0;
}

static int owner_mode(
    wchar_t **names, const wchar_t *exe,
    const wchar_t *childPidPath, const wchar_t *descendantPidPath,
    BOOL creationTimeAssignment) {
    ProbeEvents e = open_events(names);
    BOOL inJob = FALSE;
    if (!IsProcessInJob(GetCurrentProcess(), NULL, &inJob) || !inJob)
        fail("IsProcessInJob(owner)", GetLastError());
    HANDLE job = CreateJobObjectW(NULL, NULL);
    if (job == NULL) fail("CreateJobObjectW(inner)", GetLastError());

    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {0};
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    SetLastError(ERROR_SUCCESS);
    if (!SetInformationJobObject(job, JobObjectExtendedLimitInformation,
                                 &limits, (DWORD)sizeof(limits)))
        fail("SetInformationJobObject(inner)", GetLastError());
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION actual = {0};
    if (!QueryInformationJobObject(job, JobObjectExtendedLimitInformation,
                                   &actual, (DWORD)sizeof(actual), NULL))
        fail("QueryInformationJobObject(inner)", GetLastError());
    if ((actual.BasicLimitInformation.LimitFlags &
         JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE) == 0)
        fail("effective KILL_ON_JOB_CLOSE flag", ERROR_INVALID_DATA);
    DWORD handleFlags = 0;
    if (!GetHandleInformation(job, &handleFlags))
        fail("GetHandleInformation(inner)", GetLastError());
    if ((handleFlags & HANDLE_FLAG_INHERIT) != 0)
        fail("non-inheritable Job Object handle", ERROR_INVALID_DATA);

    wchar_t commandLine[4096];
    PROCESS_INFORMATION child = {0};
    _snwprintf_s(commandLine, _countof(commandLine), _TRUNCATE,
                 L"\"%s\" --child \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\"",
                 exe, names[0], names[1], names[2], names[3], names[4],
                 childPidPath, descendantPidPath);
    if (creationTimeAssignment) {
        if (!spawn_self_with_job_list(commandLine, job, &child))
            fail("CreateProcessW(STARTUPINFOEX JOB_LIST)", GetLastError());
    } else {
        if (!spawn_self(commandLine, CREATE_SUSPENDED, &child))
            fail("CreateProcessW(CREATE_SUSPENDED)", GetLastError());
        if (!AssignProcessToJobObject(job, child.hProcess))
            fail("AssignProcessToJobObject(child)", GetLastError());
        if (ResumeThread(child.hThread) == (DWORD)-1)
            fail("ResumeThread(child)", GetLastError());
    }
    CloseHandle(child.hThread);
    CloseHandle(child.hProcess);
    if (!wait_event(e.childReady, 20000, "WaitForSingleObject(childReady)"))
        fail("child-ready timeout", ERROR_TIMEOUT);
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION accounting = {0};
    if (!QueryInformationJobObject(job, JobObjectBasicAccountingInformation,
                                   &accounting, (DWORD)sizeof(accounting), NULL))
        fail("QueryInformationJobObject(accounting)", GetLastError());
    if (accounting.ActiveProcesses < 2)
        fail("child and descendant membership in inner job", ERROR_INVALID_DATA);
    set_event(e.ownerReady, "SetEvent(ownerReady)");
    // Controller terminates this test-owned owner. Its last job handle closes.
    WaitForSingleObject(e.allowMutation, INFINITE);
    close_events(e);
    CloseHandle(job);
    return 0;
}

static BOOL make_name(wchar_t *out, size_t count, DWORD pid, const wchar_t *suffix) {
    return _snwprintf_s(out, count, _TRUNCATE, L"Local\\mvx-job-%lu-%s",
                        (unsigned long)pid, suffix) > 0;
}

static void test_assignment_failure(const wchar_t *exe, wchar_t names[5][128]) {
    HANDLE job = CreateJobObjectW(NULL, NULL);
    if (job == NULL) fail("CreateJobObjectW(assignment-failure)", GetLastError());
    HANDLE queryOnly = NULL;
    if (!DuplicateHandle(GetCurrentProcess(), job, GetCurrentProcess(), &queryOnly,
                         JOB_OBJECT_QUERY, FALSE, 0))
        fail("DuplicateHandle(query-only job)", GetLastError());
    wchar_t commandLine[4096];
    _snwprintf_s(commandLine, _countof(commandLine), _TRUNCATE,
                 L"\"%s\" --descendant \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\"",
                 exe, names[0], names[1], names[2], names[3], names[4], L"unused.pid");
    PROCESS_INFORMATION child = {0};
    if (!spawn_self(commandLine, CREATE_SUSPENDED, &child))
        fail("CreateProcessW(assignment-failure child)", GetLastError());
    SetLastError(ERROR_SUCCESS);
    BOOL assigned = AssignProcessToJobObject(queryOnly, child.hProcess);
    DWORD assignmentError = assigned ? ERROR_SUCCESS : GetLastError();
    if (assigned || assignmentError != ERROR_ACCESS_DENIED)
        fail("expected restricted-handle assignment refusal", assignmentError);
    if (!TerminateProcess(child.hProcess, 77))
        fail("TerminateProcess(suspended test child)", GetLastError());
    if (WaitForSingleObject(child.hProcess, 20000) != WAIT_OBJECT_0)
        fail("suspended test child termination timeout", ERROR_TIMEOUT);
    CloseHandle(child.hThread);
    CloseHandle(child.hProcess);
    CloseHandle(queryOnly);
    CloseHandle(job);
    printf("PASS: assignment failure (query-only job handle, error=%lu) leaves only an owned suspended child, explicitly terminated\n",
           (unsigned long)assignmentError);
}

int wmain(int argc, wchar_t **argv) {
    if (argc > 1 && wcscmp(argv[1], L"--descendant") == 0)
        return descendant_mode(&argv[2], argv[7]);
    if (argc > 1 && wcscmp(argv[1], L"--child") == 0)
        return child_mode(&argv[2], argv[0], argv[7], argv[8]);
    if (argc > 1 && wcscmp(argv[1], L"--owner") == 0)
        return owner_mode(&argv[2], argv[0], argv[7], argv[8],
                          wcscmp(argv[9], L"job-list") == 0);

    BOOL creationTimeAssignment =
        argc > 1 && wcscmp(argv[1], L"--job-list") == 0;
    const wchar_t *assignmentLabel =
        creationTimeAssignment ? L"joblist" : L"suspended";
    HANDLE rejectedJob = CreateJobObjectW(NULL, NULL);
    if (rejectedJob == NULL) fail("CreateJobObjectW(reproduction)", GetLastError());
    JOBOBJECT_BASIC_LIMIT_INFORMATION rejectedBasic = {0};
    rejectedBasic.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    SetLastError(ERROR_SUCCESS);
    BOOL rejected = SetInformationJobObject(
        rejectedJob, JobObjectBasicLimitInformation,
        &rejectedBasic, (DWORD)sizeof(rejectedBasic));
    DWORD immediateError = rejected ? ERROR_SUCCESS : GetLastError();
    printf("reproduction: SetInformationJobObject(class=%d, bytes=%zu) BOOL=%d immediate_GetLastError=%lu\n",
           JobObjectBasicLimitInformation, sizeof(rejectedBasic),
           (int)rejected, (unsigned long)immediateError);
    CloseHandle(rejectedJob);
    if (rejected || immediateError != ERROR_INVALID_PARAMETER)
        fail("expected class-2 error 87 reproduction", immediateError);

    printf("native x64 ABI: pointer=%zu basic-size=%zu basic-align=%zu LimitFlags-offset=%zu Affinity-offset=%zu extended-size=%zu extended-align=%zu IoInfo-offset=%zu ProcessMemoryLimit-offset=%zu\n",
           sizeof(void *), sizeof(JOBOBJECT_BASIC_LIMIT_INFORMATION),
           __alignof(JOBOBJECT_BASIC_LIMIT_INFORMATION),
           offsetof(JOBOBJECT_BASIC_LIMIT_INFORMATION, LimitFlags),
           offsetof(JOBOBJECT_BASIC_LIMIT_INFORMATION, Affinity),
           sizeof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION),
           __alignof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION),
           offsetof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION, IoInfo),
           offsetof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION, ProcessMemoryLimit));

    wchar_t names[5][128];
    wchar_t workingDirectory[MAX_PATH];
    wchar_t childPidPath[MAX_PATH];
    wchar_t descendantPidPath[MAX_PATH];
    wchar_t suffix[MAX_PATH];
    wchar_t originalDirectory[MAX_PATH];
    if (GetCurrentDirectoryW(_countof(originalDirectory), originalDirectory) == 0)
        fail("GetCurrentDirectoryW", GetLastError());
    DWORD tempLength = GetTempPathW(_countof(workingDirectory), workingDirectory);
    if (tempLength == 0 || tempLength >= _countof(workingDirectory))
        fail("GetTempPathW", GetLastError());
    _snwprintf_s(suffix, _countof(suffix), _TRUNCATE,
                 L"mvx-job-probe-%lu-%s", (unsigned long)GetCurrentProcessId(),
                 assignmentLabel);
    size_t baseLength = wcslen(workingDirectory);
    _snwprintf_s(workingDirectory + baseLength,
                 _countof(workingDirectory) - baseLength, _TRUNCATE,
                 L"%s", suffix);
    if (!CreateDirectoryW(workingDirectory, NULL) ||
        !SetCurrentDirectoryW(workingDirectory))
        fail("create isolated working directory", GetLastError());
    _snwprintf_s(childPidPath, _countof(childPidPath), _TRUNCATE, L"%s\\child.pid",
                 workingDirectory);
    _snwprintf_s(descendantPidPath, _countof(descendantPidPath), _TRUNCATE,
                 L"%s\\descendant.pid", workingDirectory);
    const wchar_t *suffixes[] = {
        L"owner", L"child", L"descendant", L"allow", L"breakaway"
    };
    HANDLE events[5] = {0};
    SECURITY_ATTRIBUTES sa = {sizeof(sa), NULL, FALSE};
    for (int i = 0; i < 5; ++i) {
        wchar_t eventSuffix[64];
        _snwprintf_s(eventSuffix, _countof(eventSuffix), _TRUNCATE,
                     L"%s-%s", assignmentLabel, suffixes[i]);
        if (!make_name(names[i], _countof(names[i]), GetCurrentProcessId(), eventSuffix))
            fail("format event name", ERROR_INVALID_DATA);
        events[i] = CreateEventW(&sa, TRUE, FALSE, names[i]);
        if (events[i] == NULL) fail("CreateEventW", GetLastError());
    }
    test_assignment_failure(argv[0], names);

    HANDLE outer = CreateJobObjectW(NULL, NULL);
    if (outer == NULL) fail("CreateJobObjectW(outer)", GetLastError());
    BOOL alreadyInJob = FALSE;
    if (!IsProcessInJob(GetCurrentProcess(), NULL, &alreadyInJob))
        fail("IsProcessInJob(controller)", GetLastError());
    printf("controller_in_existing_job=%d; testing nested assignment via owned outer job\n",
           (int)alreadyInJob);

    wchar_t commandLine[4096];
    PROCESS_INFORMATION owner = {0};
    _snwprintf_s(commandLine, _countof(commandLine), _TRUNCATE,
                 L"\"%s\" --owner \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\" \"%s\"",
                 argv[0], names[0], names[1], names[2], names[3], names[4],
                 childPidPath, descendantPidPath,
                 creationTimeAssignment ? L"job-list" : L"suspended");
    if (!spawn_self(commandLine, CREATE_SUSPENDED, &owner))
        fail("CreateProcessW(owner)", GetLastError());
    if (!AssignProcessToJobObject(outer, owner.hProcess))
        fail("AssignProcessToJobObject(owner in outer)", GetLastError());
    if (ResumeThread(owner.hThread) == (DWORD)-1)
        fail("ResumeThread(owner)", GetLastError());
    CloseHandle(owner.hThread);

    if (!wait_event(events[0], 20000, "WaitForSingleObject(ownerReady)"))
        fail("owner-ready timeout", ERROR_TIMEOUT);
    if (WaitForSingleObject(events[4], 0) == WAIT_OBJECT_0)
        fail("child unexpectedly broke away", ERROR_ACCESS_DENIED);

    DWORD childPid = read_pid(childPidPath);
    DWORD descendantPid = read_pid(descendantPidPath);
    HANDLE childProcess = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                                      FALSE, childPid);
    if (childProcess == NULL) fail("OpenProcess(child)", GetLastError());
    HANDLE descendantProcess = OpenProcess(
        SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, descendantPid);
    if (descendantProcess == NULL) fail("OpenProcess(descendant)", GetLastError());

    // Terminate only the test-owned owner process while its child and
    // grandchild are blocked at deterministic event barriers.
    if (!TerminateProcess(owner.hProcess, 77))
        fail("TerminateProcess(test-owned owner)", GetLastError());
    if (WaitForSingleObject(owner.hProcess, 20000) != WAIT_OBJECT_0)
        fail("owner termination timeout", ERROR_TIMEOUT);
    CloseHandle(owner.hProcess);

    if (WaitForSingleObject(childProcess, 20000) != WAIT_OBJECT_0)
        fail("owned child survived owner/job close", ERROR_TIMEOUT);
    if (WaitForSingleObject(descendantProcess, 20000) != WAIT_OBJECT_0)
        fail("owned descendant survived owner/job close", ERROR_TIMEOUT);
    CloseHandle(childProcess);
    CloseHandle(descendantProcess);

    // If either controlled process survived, this deterministic release would
    // allow it to publish a marker. Confirm both handles are signaled first.
    set_event(events[3], "SetEvent(allowMutation)");
    Sleep(100);
    if (GetFileAttributesW(L"mvx-job-probe-child-late-mutation.marker") != INVALID_FILE_ATTRIBUTES ||
        GetFileAttributesW(L"mvx-job-probe-descendant-late-mutation.marker") != INVALID_FILE_ATTRIBUTES)
        fail("late mutation marker appeared", ERROR_INVALID_DATA);
    printf("PASS: extended-limit config/query, nested assignment, non-inheritable handle, owner termination, descendant death, no late marker\n");
    for (int i = 0; i < 5; ++i) CloseHandle(events[i]);
    CloseHandle(outer);
    DeleteFileW(childPidPath);
    DeleteFileW(descendantPidPath);
    SetCurrentDirectoryW(originalDirectory);
    RemoveDirectoryW(workingDirectory);
    return 0;
}
