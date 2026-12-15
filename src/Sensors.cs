using System;
using System.Text;
using System.Globalization;
using System.Threading;
using LibreHardwareMonitor.Hardware;

class Sensors {
    static string Read(ISensor[] sensors, SensorType type, string names, bool avg=false) {
        double result=0;
        int count=0;
        foreach(var sensor in sensors) {
            if(sensor.SensorType!=type || !sensor.Value.HasValue) continue;
            var name=sensor.Name;
            bool match=names=="*" || (names=="Core" ? name.Contains("Core") : ("|"+names+"|").Contains("|"+name+"|"));
            if(!match) continue;
            var value=sensor.Value.Value;
            result=avg ? result+value : count==0 ? value : Math.Max(result,value);
            count++;
        }
        return count==0 ? "-" : (avg?result/count:result).ToString(type==SensorType.Voltage?"0.000":"0.0",CultureInfo.InvariantCulture);
    }
    static void Main() {
        Console.OutputEncoding=new UTF8Encoding(false);
        var pc=new Computer {IsCpuEnabled=true,IsGpuEnabled=true};
        pc.Open();
        try {
            var line=new StringBuilder(256);
            while(true) {
                line.Clear();
                string cpu="-|-|-|-";
                foreach(var h in pc.Hardware) {
                    try {
                        h.Update();
                        var s=h.Sensors;
                        if(h.HardwareType==HardwareType.Cpu){
                            var temp=Read(s,SensorType.Temperature,"CPU Package|Core (Tctl/Tdie)|Core (Tdie)|Core (Tctl)");
                            if(temp=="-") temp=Read(s,SensorType.Temperature,"Core");
                            cpu=string.Join("|",Read(s,SensorType.Load,"CPU Total"),temp,Read(s,SensorType.Clock,"Core",true),Read(s,SensorType.Power,"CPU Package|Package"));
                        } else if(h.HardwareType.ToString().StartsWith("Gpu")){
                            line.Append('|').Append(string.Join("|",h.Name.Replace('|',' '),Read(s,SensorType.Load,"GPU Core|D3D 3D"),Read(s,SensorType.Temperature,"GPU Core|GPU Temperature"),Read(s,SensorType.Clock,"GPU Core"),Read(s,SensorType.Power,"GPU Package|GPU Board|GPU Power|GPU Total|GPU Board Power"),Read(s,SensorType.SmallData,"GPU Memory Used|D3D Dedicated Memory Used|GPU Dedicated Memory Used"),Read(s,SensorType.Fan,"*"),Read(s,SensorType.Voltage,"GPU Core|GPU Core Voltage|GPU Voltage")));
                        }
                    } catch(Exception ex) { if(!reported){ Console.Error.WriteLine(ex);reported=true;} }
                }
                Console.WriteLine(cpu+line.ToString());
                Thread.Sleep(1000);
            }
        } finally { pc.Close(); }
    }
    static bool reported;
}
