// Мост между программой на Rust и драйверами BatteryHub: один вызов = один опрос.
// Порядок драйверов взят из devices.cpp оригинала, он важен: раньше стоящий забирает устройство себе.
//
// Отличие от оригинала: полный проход по всем драйверам делается редко, а между ними работают только те,
// чьи устройства сейчас подключены. Список HID тоже перечитывается только при полном проходе.
#include "drivers/drivers.h"

#include <setupapi.h>
#include <initguid.h>
#include <devpkey.h>

#include <cwchar>

namespace {

enum Group { kUsb, kBluetooth, kJbl, kAlways };
struct Driver {
    void (*poll)(PollContext&);
    Group group;
};
const Driver kDrivers[] = {
    { PollSinowealthReceiver, kUsb },
    { PollGlorious, kUsb },
    { PollGloriousModelI2, kUsb },
    { PollAula, kUsb },
    { PollAulaMouse, kUsb },
    { PollAulaHeadset, kUsb },
    { PollEweadn, kUsb },
    { PollDareu, kUsb },
    { PollPiao, kUsb },
    { PollZenith, kUsb },
    { PollDarmoshark, kUsb },
    { PollDarmosharkNrf, kUsb },
    { PollWaizowlOgm, kUsb },
    { PollAtkSerial, kUsb },
    { PollAtkMercury, kUsb },
    { PollAtkKeyboard, kUsb },
    { PollRedragonEvision, kUsb },
    { PollPulsar, kUsb },
    { PollAtkBitmouse, kUsb },
    { PollChimera, kUsb },
    { PollHub5565Headsets, kUsb },
    { PollHecateG5mPro, kUsb },
    { PollKysona, kUsb },
    { PollKeychron, kUsb },
    { PollIChipKeyboard, kUsb },
    { PollCherry, kUsb },
    { PollNuphy, kUsb },
    { PollWobkey, kUsb },
    { PollNuphyHalo96, kUsb },
    { PollCrociris, kUsb },
    { PollXiberia, kUsb },
    { PollArbiter, kUsb },
    { PollLamzu, kUsb },
    { PollEndgame, kUsb },
    { PollEndgameWe, kUsb },
    { PollVaxee, kUsb },
    { PollWlmouse, kUsb },
    { PollFinalmouse, kUsb },
    { PollScyrox, kUsb },
    { PollPwnage, kUsb },
    { PollNinjutso, kUsb },
    { PollSprime, kUsb },
    { PollRawm, kUsb },
    { PollBloody, kUsb },
    { PollAkko, kUsb },
    { PollAkkoKeyboard, kUsb },
    { PollRongyuan, kUsb },
    { PollVgnTurbo, kUsb },
    { PollVgnClient, kUsb },
    { PollAulaF99Max, kUsb },
    { PollSonix, kUsb },
    { PollSonixFefc, kUsb },
    { PollAjazzAj200p, kUsb },
    { PollHecateG5, kUsb },
    { PollFnatic, kUsb },
    { PollEweadnX23, kUsb },
    { PollViaDongle, kUsb },
    { PollSemico, kUsb },
    { PollAjazzAk992, kUsb },
    { PollSonyInzone, kUsb },
    { PollPlayStationLink, kUsb },
    { PollFractal, kUsb },
    { PollJabra, kUsb },
    { PollJbl, kUsb },
    { PollIkf, kUsb },
    { PollRog, kUsb },
    { PollZowie, kUsb },
    { PollRoyalKludge, kUsb },
    { PollMchose, kUsb },
    { PollMchoseA5, kUsb },
    { PollRapoo, kUsb },
    { PollAreson, kUsb },
    { PollMchoseG3, kUsb },
    { PollMsi, kUsb },
    { PollMachenike, kUsb },
    { PollNiceboy, kUsb },
    { PollMchoseModern, kUsb },
    { PollXiaomi, kUsb },
    { PollMchoseHeadset, kUsb },
    { PollMchoseV9Pro, kUsb },
    { PollMchoseV9Turbo, kUsb },
    { PollVgn, kUsb },
    { PollMchoseKeyboard, kUsb },
    { PollMiscMice, kUsb },
    { PollFantech, kUsb },
    { PollRaigor, kUsb },
    { PollDexp, kUsb },
    { PollGamebooster, kUsb },
    { PollSolakaka, kUsb },
    { PollRazerHeadsets, kUsb },
    { PollRazerKrakenV3Pro, kUsb },
    { PollBarracudaPro, kUsb },
    { PollHyperX, kUsb },
    { PollLogitechG435, kUsb },
    { PollLogitechG435Acb, kUsb },
    { PollGraphite, kUsb },
    { PollLogitechG435Jieli, kUsb },
    { PollLogitechG735, kUsb },
    { PollLogitechCenturion, kUsb },
    { PollLogitechG321, kUsb },
    { PollAstro, kUsb },
    { PollLogitech, kUsb },
    { PollRazer, kUsb },
    { PollSteelSeriesElite, kUsb },
    { PollSteelSeriesOmni, kUsb },
    { PollSteelSeries, kUsb },
    { PollAudeze, kUsb },
    { PollEndorfy, kUsb },
    { PollTurtleBeach, kUsb },
    { PollRoccat, kUsb },
    { PollAkg, kUsb },
    { PollNzxt, kUsb },
    { PollPlantronics, kUsb },
    { PollScuf, kUsb },
    { PollCorsair, kUsb },
    { PollCoolerMaster, kUsb },
    { PollPlayStation, kUsb },
    { PollSwitchPro, kUsb },
    { PollSteamController, kUsb },
    { PollGameSir, kUsb },
    { PollFlydigi, kUsb },
    { PollGameSirCyclone, kUsb },
    { PollGameSirSapjoy, kUsb },
    { PollGameSirBle, kUsb },
    { Poll8BitDo, kUsb },
    { PollBeitong, kUsb },
    { PollMojhon, kUsb },
    { PollSonyPulse3d, kUsb },
    { PollAirPods, kBluetooth },
    { PollPhoneLink, kUsb },
    { PollGalaxyBuds, kBluetooth },
    { PollNothingEar, kBluetooth },
    { PollSonyHeadphones, kBluetooth },
    { PollMotoBuds, kBluetooth },
    { PollMarshall, kBluetooth },
    { PollSoundcore, kBluetooth },
    { PollMoondrop, kUsb },
    { PollDarkrim, kUsb },
    { PollAlienware, kUsb },
    { PollMaono, kUsb },
    { PollPressPlayIcarus, kUsb },
    { PollMl903Nearlink, kUsb },
    { PollHidBatteryClass, kUsb },
    { PollHeadsetControl, kUsb },
    { PollJblSpeaker, kJbl },
    { PollBluetooth, kBluetooth },
    { PollGenericHid, kUsb },
    { PollAutoDetect, kUsb },
    { PollArmorX, kUsb },
    { PollXInput, kUsb },
    { PollUnsupported, kAlways },
    { TagBluetoothControllers, kBluetooth },
};
constexpr size_t kCount = sizeof(kDrivers) / sizeof(kDrivers[0]);

bool g_active[kCount];
bool g_btPaired = false, g_jblPaired = false;
std::vector<HidColl> g_colls;
bool g_btHid = false;  // есть HID по Bluetooth: у них состояние связи надо перечитывать каждый раз

// Есть ли сопряжённые Bluetooth-устройства и колонки JBL: без них эти драйверы не запускаются вовсе.
void LookForBluetooth() {
    g_btPaired = g_jblPaired = false;
    for (const wchar_t* bus : { L"BTHENUM", L"BTHLE" }) {
        HDEVINFO di = SetupDiGetClassDevsW(nullptr, bus, nullptr, DIGCF_ALLCLASSES | DIGCF_PRESENT);
        if (di == INVALID_HANDLE_VALUE) continue;
        SP_DEVINFO_DATA dd{ sizeof(dd) };
        for (DWORD i = 0; SetupDiEnumDeviceInfo(di, i, &dd); i++) {
            g_btPaired = true;
            wchar_t name[256] = {};
            DEVPROPTYPE t = 0;
            if (SetupDiGetDevicePropertyW(di, &dd, &DEVPKEY_Device_FriendlyName, &t, (PBYTE)name, sizeof(name) - sizeof(wchar_t),
                                          nullptr, 0) && t == DEVPROP_TYPE_STRING && wcsstr(name, L"JBL"))
                g_jblPaired = true;
        }
        SetupDiDestroyDeviceInfoList(di);
    }
}

template <size_t N>
void Copy(wchar_t (&to)[N], const std::wstring& from) {
    size_t n = from.size() < N - 1 ? from.size() : N - 1;
    wmemcpy(to, from.c_str(), n);
    to[n] = 0;
}

}  // namespace

extern "C" {

// Раскладка повторена в src/drivers.rs.
struct BridgeDevice {
    wchar_t key[128];
    wchar_t name[96];
    wchar_t level[32];
    wchar_t detail[128];
    int kind;
    int percent;
    int graceSec;
    unsigned retryMs;
    unsigned short vid;
    unsigned char charging, full, asleep, connected, unsupported, wired;
};

int bridge_poll(int full, int unknown, BridgeDevice* out, int cap) {
    try {
        SetAutoDetectEnabled(unknown != 0);
        if (full || g_btHid) {
            g_colls = EnumHid();
            g_btHid = false;
            for (const auto& c : g_colls)
                for (const wchar_t* id : { L"{00001124-", L"{00001812-" }) g_btHid |= c.path.find(id) != std::wstring::npos;
        }
        if (full) LookForBluetooth();
        PollContext ctx;
        ctx.colls = g_colls;
        for (size_t i = 0; i < kCount; i++) {
            const Driver& d = kDrivers[i];
            if (d.group == kBluetooth && !g_btPaired) continue;
            if (d.group == kJbl && !g_jblPaired) continue;
            if (d.group == kAlways ? !full : !full && !g_active[i]) continue;
            const size_t before = ctx.out.size() + ctx.claimed.size() + ctx.lookedUp.size();
            d.poll(ctx);
            if (full) g_active[i] = ctx.out.size() + ctx.claimed.size() + ctx.lookedUp.size() != before;
        }
        int n = 0;
        for (const DeviceStatus& s : DedupeByKey(std::move(ctx.out))) {
            if (n >= cap) break;
            BridgeDevice& b = out[n++];
            b = {};
            Copy(b.key, s.key);
            Copy(b.name, s.name);
            Copy(b.level, s.levelText);
            Copy(b.detail, s.detail);
            b.kind = (int)s.kind;
            b.percent = s.percent;
            b.graceSec = s.graceSec;
            b.retryMs = s.retryAfterMs;
            b.vid = s.vid;
            b.charging = s.charging;
            b.full = s.full;
            b.asleep = s.asleep;
            b.connected = s.connected;
            b.unsupported = s.unsupported;
            b.wired = s.via == L"USB cable" || s.via == L"USB";
        }
        return n;
    } catch (...) {
        return -1;
    }
}

int bridge_size() { return (int)sizeof(BridgeDevice); }

void bridge_shutdown() { ShutdownAirPods(); }
}
