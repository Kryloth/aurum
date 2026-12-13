//+------------------------------------------------------------------+
//| AurumTickPush.mq5                                                |
//| Pushes live gold ticks to Aurum on 127.0.0.1:47331               |
//+------------------------------------------------------------------+
#property service
#property copyright "Aurum"
#property version   "1.00"

input string InpSymbol = "XAUUSD247";
input string InpHost   = "127.0.0.1";
input int    InpPort   = 47331;

int    sock = INVALID_HANDLE;
ulong  last_msc = 0;
double last_bid = 0.0;
double last_ask = 0.0;

bool EnsureSocket()
  {
   if(sock != INVALID_HANDLE && SocketIsConnected(sock))
      return true;
   if(sock != INVALID_HANDLE)
     {
      SocketClose(sock);
      sock = INVALID_HANDLE;
     }
   sock = SocketCreate();
   if(sock == INVALID_HANDLE)
      return false;
   if(!SocketConnect(sock, InpHost, InpPort, 200))
     {
      SocketClose(sock);
      sock = INVALID_HANDLE;
      return false;
     }
   return true;
  }

void PushTick(const MqlTick &tick)
  {
   if(!EnsureSocket())
      return;
   string msg = StringFormat("%s|%I64d|%.10f|%.10f\n", InpSymbol, tick.time_msc, tick.bid, tick.ask);
   uchar data[];
   int n = StringToCharArray(msg, data, 0, WHOLE_ARRAY, CP_UTF8);
   if(n <= 1)
      return;
   if(SocketSend(sock, data, n - 1) < 0)
     {
      SocketClose(sock);
      sock = INVALID_HANDLE;
     }
  }

void OnStart()
  {
   SymbolSelect(InpSymbol, true);
   while(!IsStopped())
     {
      MqlTick tick;
      if(SymbolInfoTick(InpSymbol, tick))
        {
         if(tick.time_msc != last_msc || tick.bid != last_bid || tick.ask != last_ask)
           {
            last_msc = tick.time_msc;
            last_bid = tick.bid;
            last_ask = tick.ask;
            PushTick(tick);
           }
        }
      Sleep(1);
     }
   if(sock != INVALID_HANDLE)
     {
      SocketClose(sock);
      sock = INVALID_HANDLE;
     }
  }
