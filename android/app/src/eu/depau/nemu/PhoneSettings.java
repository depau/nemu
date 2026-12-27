package eu.depau.nemu;

import android.app.AlertDialog;
import android.os.Build;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Switch;
import android.widget.TextView;

import java.io.IOException;
import java.util.function.Supplier;

/** The page about one phone. */
final class PhoneSettings extends Page {
    private final Device device;
    private final SkinList skins;
    private final View skinList;
    private final Switch sim;

    PhoneSettings(MainActivity a, ViewGroup parent, Device d) {
        super(a, parent, d.name, R.layout.phone_settings);
        device = d;
        action(R.drawable.ic_edit, "Rename", () -> EditDialog.name(a, "Rename", "Save", d.name, null, name -> {
            d.name = name;
            d.save();
            title(name);
            a.changed();
        }));
        ((TextView) find(R.id.model)).setText("Model " + Firmware.MODEL);
        ((TextView) find(R.id.firmware)).setText("Firmware " + Firmware.VERSION);
        find(R.id.restart).setOnClickListener(v -> a.restart());

        skinList = find(R.id.skin_list);
        skins = new SkinList((ViewGroup) skinList, () -> d.skin, id -> a.wear(d, id),
            () -> a.showSkins(id -> a.wear(d, id)));
        find(R.id.skin).setOnClickListener(v -> {
            Motion.change(find(R.id.sections));
            open(skinList.getVisibility() != View.VISIBLE);
        });
        open(false);

        sim = find(R.id.fake_sim);
        sim.setChecked(d.fakeSim);
        sim.setOnCheckedChangeListener((v, on) -> {
            if (on && !d.simUsed && !d.fakeSim && d.hasStorage()) {
                sim.setChecked(false);
                Ui.ask(a, "Use the fake SIM?", "The next start deletes this phone's call log for good.", "Use", true,
                    () -> useSim(true));
            } else if (on != d.fakeSim) {
                useSim(on);
            }
        });
        identifiers();
        find(R.id.reset).setOnClickListener(v -> Ui.ask(a, "Reset the identifiers?", "Bluetooth pairings are lost.",
            "Reset", false, () -> {
                d.newIdentity();
                edited();
            }));

        find(R.id.duplicate).setOnClickListener(v -> EditDialog.name(a, "Duplicate this phone?", "Duplicate",
            Device.freeName(a, d.name), "The copy has the same contents, but identifiers of its own. Bluetooth pairings have to be made again there.",
            this::duplicate));
        find(R.id.erase).setOnClickListener(v -> Ui.ask(a, "Erase " + d.name + "?",
            "Contacts, messages, apps and settings on it are deleted for good. It starts again with firmware "
                + Firmware.VERSION + ".", "Erase", true, () -> delete(true)));
        find(R.id.delete).setOnClickListener(v -> Ui.ask(a, "Delete " + d.name + "?",
            "The phone with its contacts, messages, apps and settings is deleted for good.", "Delete", true, () -> delete(false)));
    }

    @Override void update() {
        Ui.show(find(R.id.restart_line), phone.on(device) && phone.needsRestart());
        find(R.id.restart).setEnabled(phone.state() != Phone.State.SAVING);
    }

    @Override void skinChanged() {
        ((TextView) find(R.id.skin_name)).setText(SkinList.name(activity, device.skin));
        skins.mark();
    }

    @Override void skinsChanged() { open(skinList.getVisibility() == View.VISIBLE); }

    private void open(boolean open) {
        Ui.show(skinList, open);
        ((TextView) find(R.id.skin_name)).setText(SkinList.name(activity, device.skin));
        find(R.id.skin_arrow).animate().rotation(open ? 180 : 0).setDuration(250).setInterpolator(Motion.STANDARD);
        if (Build.VERSION.SDK_INT >= 30) find(R.id.skin).setStateDescription(open ? "Expanded" : "Collapsed");
        if (open) skins.fill();
    }

    private void useSim(boolean on) {
        device.fakeSim = on;
        sim.setChecked(on);
        device.save();
        update();
    }

    private void identifiers() {
        ViewGroup list = find(R.id.identifiers);
        list.removeAllViews();
        row(list, "IMEI", device.imei, () -> EditDialog.imei(activity, device, this::edited));
        row(list, "Bluetooth address", device.bluetooth, () -> EditDialog.bluetooth(activity, device, this::edited));
        row(list, "Serial number", device.serial + "\n" + device.longSerial,
            () -> EditDialog.serial(activity, device, this::edited));
    }

    private void row(ViewGroup list, String label, String value, Runnable edit) {
        View row = LayoutInflater.from(activity).inflate(R.layout.id_row, list, false);
        ((TextView) row.findViewById(R.id.label)).setText(label);
        ((TextView) row.findViewById(R.id.value)).setText(value);
        row.setOnClickListener(v -> edit.run());
        list.addView(row);
    }

    private void edited() {
        device.save();
        identifiers();
        update();
    }

    private void duplicate(String name) {
        work("Duplicating\u2026", () -> {
            try {
                phone.duplicate(device, name);
                return "";
            } catch (IOException e) {
                return Storage.reason(e);
            }
        }, "The phone was not duplicated");
    }

    private void delete(boolean contentsOnly) {
        work(contentsOnly ? "Erasing\u2026" : "Deleting\u2026", () -> {
            phone.delete(device, contentsOnly);
            return "";
        }, "");
    }

    /** Something that takes a moment; then Home, or the reason why it failed. */
    private void work(String what, Supplier<String> work, String failure) {
        View busy = LayoutInflater.from(activity).inflate(R.layout.status, null);
        busy.setPadding(Ui.dp(activity, 24), Ui.dp(activity, 24), Ui.dp(activity, 24), Ui.dp(activity, 24));
        Ui.status(busy, 0, 0, what);
        AlertDialog wait = new AlertDialog.Builder(activity).setView(busy).setCancelable(false).show();
        Ui.later(work, problem -> {
            if (activity.isDestroyed()) return;
            wait.dismiss();
            if (problem.isEmpty()) activity.show(MainActivity.Place.HOME);
            else Ui.show(new AlertDialog.Builder(activity).setTitle(failure).setMessage(problem).setPositiveButton("Close", null));
        });
    }
}
